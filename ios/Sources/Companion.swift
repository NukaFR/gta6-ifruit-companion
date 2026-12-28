// SPDX-License-Identifier: GPL-3.0-or-later
import SwiftUI
import UIKit

@MainActor final class Companion: ObservableObject {
    @Published var pairing: Pairing? = Vault.load()
    @Published var status: Status?
    @Published var frame: VideoFrame?
    @Published var message = "Déconnecté"
    @Published var busy = false
    @Published var connected = false
    @Published var notice: Status.Notice?
    private var api: API?
    private var socket: URLSessionWebSocketTask?
    private var socketSession: URLSession?
    private var socketReader: Task<Void,Never>?
    @Published private var socketReady = false
    private var video: VideoStream?
    private var poll: Task<Void,Never>?
    private var connectionID = UUID()
    private var lastStatus: TimeInterval=0
    private var lastNotice = 0
    private var gestureRoute: UInt32?
    private var gestureBlocked = false
    private var contact: (route:UInt32,x:Double,y:Double)?
    private var inputTask: Task<Void,Never>?
    private var waitingInput = false
    private var lastLook = CGPoint.zero

    func pair(base:String,token:String,pin:String,link:String) async {
        busy=true;defer{busy=false}
        do {
            let p: Pairing
            if !link.isEmpty { p=try await API.redeem(PairLink.parse(link)) }
            else { p=Pairing(base:try Pairing.endpoint(base),token:token,pin:pin);try p.validate() }
            _=try await API(p).status();try Vault.save(p);pairing=p;connect()
        } catch { message=(error as? ProtocolError)?.message ?? "Connexion impossible. Vérifie le réseau et le jeu." }
    }
    func connect() {
        disconnect();guard let p=pairing else{return}
        let a=API(p);api=a;connected=true;message="Connexion au jeu…"
        let id=connectionID
        poll=Task { [weak self] in
            while !Task.isCancelled {
                do {
                    let s=try await a.status();guard let self,self.connectionID==id else{return}
                    if let contact=self.contact,contact.route != s.route || !s.ready { self.cancelContact() }
                    self.status=s;self.lastStatus=ProcessInfo.processInfo.systemUptime;self.message=s.game_hooked==true ? "Connecté" : "En attente du jeu"
                    if let n=s.notice,n.id>0,n.id != self.lastNotice { self.lastNotice=n.id; self.notice=n; UINotificationFeedbackGenerator().notificationOccurred(.success) } else if s.notice == nil { self.notice=nil }
                    if self.video==nil { self.openVideo(p,id:id) }
                    if self.socket==nil { self.openSocket(p,id:id) }
                } catch { guard let self,self.connectionID==id else{return};self.status=nil;self.frame=nil;self.cancelContact();self.closeSocket();self.message="Connexion interrompue, nouvelle tentative…" }
                try? await Task.sleep(nanoseconds:500_000_000)
            }
        }
    }
    private func openVideo(_ p:Pairing,id:UUID) {
        let v=VideoStream(onFrame:{[weak self] f in Task{@MainActor in guard let self,self.connectionID==id else{return};self.frame=f}}, onEnd:{[weak self] in Task{@MainActor in guard let self,self.connectionID==id else{return};self.video=nil;self.frame=nil;self.cancelContact()}})
        video=v;do{try v.start(p)}catch{video=nil}
    }
    private func openSocket(_ p:Pairing,id:UUID) {
        do {
            var request=try p.request("/api/ws")
            guard let url=request.url,var c=URLComponents(url:url,resolvingAgainstBaseURL:false) else{return}
            c.scheme = c.scheme == "https" ? "wss" : "ws"
            guard let wsURL=c.url else{return};request.url=wsURL
            // Same authenticated LAN endpoint; never place credentials in the URL.
            let session=URLSession(configuration:.ephemeral,delegate:NoRedirect(),delegateQueue:nil)
            let task=session.webSocketTask(with:request);task.maximumMessageSize=256*1024
            socketSession=session;socket=task;task.resume()
            socketReader=Task { [weak self] in
                do {
                    while !Task.isCancelled {
                        let m=try await task.receive()
                        guard let self,self.connectionID==id,self.socket===task else{return}
                        guard case .string(let value)=m,let data=value.data(using:.utf8),
                              let json=try JSONSerialization.jsonObject(with:data) as? [String:Any] else{continue}
                        if json["t"] as? String == "status" {
                            let s=try JSONDecoder().decode(Status.self,from:data)
                            if let old=self.contact,old.route != s.route || !s.ready {self.cancelContact()}
                            self.status=s;self.lastStatus=ProcessInfo.processInfo.systemUptime
                            self.socketReady=true
                        } else if json["t"] as? String == "error" {
                            self.message="Commande refusée par le jeu."
                            self.cancelContact()
                        }
                    }
                } catch {
                    guard let self,self.connectionID==id,self.socket===task else{return}
                    self.closeSocket()
                }
            }
        } catch { message="Canal de commandes indisponible." }
    }
    private func closeSocket(){
        if gestureRoute != nil {gestureBlocked=true}; contact=nil;socketReady=false
        socketReader?.cancel();socketReader=nil
        inputTask?.cancel();inputTask=nil
        socket?.cancel(with:.goingAway,reason:nil);socket=nil
        socketSession?.invalidateAndCancel();socketSession=nil
    }
    var ready: Bool {
        guard socketReady,let s=status,let f=frame,s.ready,s.route==f.route else{return false}
        let now=ProcessInfo.processInfo.systemUptime
        return now-lastStatus<2.0 && now-f.stamp<1.8
    }
    private func call(_ path:String,_ values:[String:String],route:UInt32?=nil) {
        guard socketReady,let task=socket else{return};let id=connectionID;let previous=inputTask
        let sentAt=ProcessInfo.processInfo.systemUptime
        var command:[String:Any]=["t":String(path.split(separator:"/").last ?? "")]
        for (k,v) in values {
            if ["x","y","dx","dy"].contains(k),let n=Double(v) {command[k]=n}
            else if ["ms","down","cancel"].contains(k),let n=Int(v) {command[k]=n}
            else {command[k]=v}
        }
        if let route {command["route_id"]=route}
        guard let data=try? JSONSerialization.data(withJSONObject:command),let json=String(data:data,encoding:.utf8) else{return}
        inputTask=Task { [weak self] in
            await previous?.value
            guard !Task.isCancelled,let self,self.connectionID==id,self.socket===task,self.socketReady else{return}
            if values["cancel"] != "1" {
                guard ProcessInfo.processInfo.systemUptime-sentAt<0.7 else{self.closeSocket();return}
                if let route, !self.ready || self.status?.route != route { self.closeSocket();return }
            }
            do { try await task.send(.string(json)) } catch {if self.socket===task {self.closeSocket();self.message="Canal de commandes interrompu."}}
        }
    }
    func wake(){ guard connected,socketReady,status?.game_hooked==true else{return};call("/api/unlock",[:]) }
    func stow(){ cancelContact();call("/api/lock",[:]) }
    func disconnect(){
        poll?.cancel();poll=nil;closeSocket();gestureRoute=nil;gestureBlocked=false;connectionID=UUID();video?.stop();video=nil;api=nil;connected=false;status=nil;frame=nil;message="Déconnecté";notice=nil
    }
    func forget(){disconnect();Vault.clear();pairing=nil}
    func button(_ btn:String){
        guard ready,let s=status,!(s.back_only == true && btn != "B") else{return}
        // MVP: common navigation only, no unscoped gamepad commands.
        guard ["UP","DOWN","LEFT","RIGHT","A","B"].contains(btn) else{return}
        call("/api/input",["btn":btn,"ms":"55"],route:s.route);UISelectionFeedbackGenerator().selectionChanged()
    }
    func camera(_ action:String){ guard ready,let s=status,s.camera==true,["take","selfie","light","zoom_in","zoom_out","exit"].contains(action) else{return};call("/api/camera",["action":action],route:s.route) }
    func tap(_ point:CGPoint, start:CGPoint, end:Bool){
        defer { if end {gestureRoute=nil;gestureBlocked=false} }
        guard !gestureBlocked,ready,let s=status else {cancelContact(); if !end {gestureBlocked=true};return}
        if gestureRoute == nil {
            if end {return}
            gestureRoute=s.route
        }
        guard gestureRoute==s.route else {cancelContact();gestureBlocked=true;return}
        if s.camera==true { if !end { let dx=Double(point.x-lastLook.x)*512,dy=Double(point.y-lastLook.y)*1024;if contact != nil,!waitingInput{sendLook(dx,dy,route:s.route)};contact=(s.route,Double(point.x),Double(point.y));lastLook=point } else { contact=nil };return }
        guard s.touch==true,s.back_only != true,s.landscape != true else{return}
        let x=Double(max(0,min(1,point.x))),y=Double(max(0,min(1,point.y)))
        if end {
            guard let old=contact,old.route==s.route else{return};contact=nil
            call("/api/touch",["x":String(x),"y":String(y),"down":"0"],route:old.route);UISelectionFeedbackGenerator().selectionChanged()
        } else if contact==nil {
            contact=(s.route,x,y);call("/api/touch",["x":String(x),"y":String(y),"down":"1"],route:s.route)
        } else if let old=contact,old.route==s.route, hypot(x-old.x,y-old.y)>0.035,!waitingInput {
            contact=(s.route,x,y);waitingInput=true;call("/api/touch",["x":String(x),"y":String(y),"down":"1"],route:s.route)
            Task{ try? await Task.sleep(nanoseconds:100_000_000);waitingInput=false }
        }
    }
    private func sendLook(_ dx:Double,_ dy:Double,route:UInt32){waitingInput=true;call("/api/look",["dx":String(dx),"dy":String(dy)],route:route);Task{try? await Task.sleep(nanoseconds:100_000_000);waitingInput=false}}
    private func cancelContact(){ if gestureRoute != nil {gestureBlocked=true}; if let old=contact { contact=nil; if status?.camera != true {call("/api/touch",["x":String(old.x),"y":String(old.y),"down":"0","cancel":"1"],route:old.route)} } }
}
