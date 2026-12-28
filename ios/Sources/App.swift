// SPDX-License-Identifier: GPL-3.0-or-later
import SwiftUI

@main struct iFruitApp: App {
    @StateObject private var companion = Companion()
    var body: some Scene { WindowGroup { RootView().environmentObject(companion).preferredColorScheme(.dark) } }
}

struct RootView: View {
    @EnvironmentObject var model: Companion
    @Environment(\.scenePhase) var phase
    @State private var setup=false
    @State private var address=""
    @State private var token=""
    @State private var pin=""
    @State private var link=""
    @State private var proposal: PairLink?
    @AppStorage("immersivePhone") private var immersivePhone = true
    @State private var controlsExpanded = false
    @State private var edgeSwipe: PhoneEdgeSwipe?
    private var immersiveActive: Bool {
        immersivePhone && model.phoneCall == nil && model.frame != nil && model.status?.phone_visible == true
    }
    var body: some View {
        VStack(spacing:immersiveActive ? 0 : 12){
            if !immersiveActive { HStack {
                VStack(alignment:.leading,spacing:4){Text("iFruit").font(.title2.bold());Text(model.message).font(.caption).foregroundStyle(.secondary)}
                Spacer();Circle().fill(model.ready ? .green : .orange).frame(width:8,height:8)
                Button { setup=true } label:{Image(systemName:"gearshape").font(.title2).padding(10)}.accessibilityLabel("Réglages")
            }.padding(.horizontal,18) }
            if let notice=model.notice, model.phoneCall==nil { HStack{Image(systemName:notice.kind=="call" || notice.kind=="ring" ? "phone.fill":"message.fill");VStack(alignment:.leading){Text(notice.name).font(.headline);Text(notice.body ?? "Appel entrant").font(.caption).lineLimit(2)};Spacer();Button {model.notice=nil} label:{Image(systemName:"xmark.circle.fill")}}.padding(12).background(.thinMaterial,in:RoundedRectangle(cornerRadius:16)).padding(.horizontal) }
            GeometryReader { geo in
                ZStack {
                    RoundedRectangle(cornerRadius:immersiveActive ? 0 : 25).fill(Color(white:0.065))
                    if let call=model.phoneCall {
                        VStack(spacing:24) {
                            Image(systemName:call.phase == .ringing ? "phone.waveform.fill" : "phone.fill").font(.system(size:52)).foregroundStyle(.cyan)
                            Text(call.name).font(.largeTitle.bold()).multilineTextAlignment(.center)
                            Text(call.label).foregroundStyle(.secondary)
                            HStack(spacing:24) {
                                ForEach(call.actions,id:\.self) { action in
                                    Button { model.callAction(action) } label: {
                                        VStack(spacing:8) {
                                            Image(systemName:action == .answer ? "phone.fill" : "phone.down.fill").font(.title2).frame(width:64,height:64).background(action == .answer ? Color.green : Color.red,in:Circle())
                                            Text(action == .answer ? "Répondre" : action == .decline ? "Refuser" : action == .cancel ? "Annuler" : "Raccrocher").font(.caption)
                                        }.foregroundStyle(.white)
                                    }.disabled(model.callPending)
                                }
                            }.buttonStyle(.plain)
                            if model.callPending { ProgressView("Commande envoyée…") }
                        }.padding(24)
                    } else if let frame=model.frame,model.status?.phone_visible==true {
                        let ratio=frame.image.size.width/frame.image.size.height
                        let width=min(geo.size.width,geo.size.height*ratio),height=width/ratio
                        Image(uiImage:frame.image).resizable().frame(width:width,height:height).clipShape(RoundedRectangle(cornerRadius:immersiveActive ? 0 : 16))
                            .overlay {
                                Rectangle().fill(.clear).contentShape(Rectangle())
                                    .gesture(DragGesture(minimumDistance:0,coordinateSpace:.local)
                                        .onChanged { v in handlePhoneDrag(v,width:width,height:height,end:false) }
                                        .onEnded { v in handlePhoneDrag(v,width:width,height:height,end:true) })
                            }
                            .onDisappear { edgeSwipe=nil }
                            .accessibilityLabel("Écran du téléphone en jeu")
                            .accessibilityAction(named: Text("Retour")) { performBack() }
                        if !model.ready { VStack { HStack{Spacer();Text(model.status?.view_only==true ? "Lecture seule" : "Synchronisation").font(.caption.bold()).padding(8).background(.ultraThinMaterial,in:Capsule())};Spacer() }.padding(12).allowsHitTesting(false) }
                    } else {
                        VStack(spacing:18){Image(systemName:"iphone").font(.system(size:56,weight:.thin)).foregroundStyle(.cyan); Text(model.connected ? "Téléphone rangé" : "Ton téléphone de Vice City").font(.headline);Text(model.connected ? "Ouvre iFruit dans le jeu." : "Connecte ton iPhone à PengVIn sur le même réseau.").font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center);Button(model.connected ? "Ouvrir iFruit" : "Appairer mon iPhone"){ if model.connected {model.wake()} else {setup=true} }.buttonStyle(.borderedProminent).tint(.cyan).foregroundStyle(.black)}.padding(25)
                    }
                }.frame(maxWidth:.infinity,maxHeight:.infinity)
            }.padding(.horizontal,immersiveActive ? 0 : 12)
            if !immersiveActive { controlPanel }
        }
        .padding(.vertical,immersiveActive ? 0 : 8)
        .background(Color.black.ignoresSafeArea())
        .overlay(alignment:.bottom) {
            if immersiveActive {
                VStack(spacing:8) {
                    if controlsExpanded {
                        HStack {
                            Text(model.message).font(.caption).foregroundStyle(.secondary)
                            Spacer()
                            Button { controlsExpanded=false; setup=true } label: { Label("Réglages",systemImage:"gearshape") }
                            Button { controlsExpanded=false } label: { Image(systemName:"xmark.circle.fill") }.accessibilityLabel("Masquer les commandes")
                        }.font(.subheadline)
                        controlPanel
                    }
                    Button {
                        controlsExpanded.toggle()
                    } label: {
                        Image(systemName:controlsExpanded ? "chevron.down" : "ellipsis")
                            .font(.system(size:16,weight:.semibold))
                            .frame(width:56,height:30)
                            .background(.ultraThinMaterial,in:Capsule())
                            .contentShape(Rectangle())
                    }.buttonStyle(.plain)
                     .accessibilityLabel(controlsExpanded ? "Masquer les commandes" : "Afficher les commandes")
                     .accessibilityHint("Donne accès aux réglages, au retour et aux commandes du jeu.")
                }
                .padding(controlsExpanded ? 12 : 4)
                .background {
                    if controlsExpanded { RoundedRectangle(cornerRadius:22).fill(.regularMaterial) }
                }
                .padding(.horizontal,12)
                .padding(.bottom,4)
            }
        }
        .statusBarHidden(immersiveActive)
        .onChange(of:immersiveActive) { _,_ in controlsExpanded=false }
        .sheet(isPresented:$setup){setupView}
        .task { if model.pairing != nil && !model.connected {model.connect()} }
        .onChange(of:phase){_,new in if new != .active { edgeSwipe=nil }; model.setForeground(new == .active); if new == .background {model.disconnect()} else if new == .active && model.pairing != nil && !setup && !model.connected {model.connect()} }
        .onOpenURL { url in link=url.absoluteString;proposal=try? PairLink.parse(link);setup=true }
    }
    @ViewBuilder private var controlPanel: some View {
            if model.phoneCall==nil && model.status?.camera==true {
                HStack { control("minus.magnifyingglass","Zoom −"){model.camera("zoom_out")};control("camera.shutter.button","Photo"){model.camera("take")};control("plus.magnifyingglass","Zoom +"){model.camera("zoom_in")};control("arrow.triangle.2.circlepath.camera","Selfie"){model.camera("selfie")} }.disabled(!model.ready)
            } else if model.phoneCall==nil && model.status?.phone_visible==true {
                HStack(spacing:8){control("chevron.left","Gauche"){model.button("LEFT")};control("chevron.up","Haut"){model.button("UP")};control("checkmark.circle","Valider"){model.button("A")};control("chevron.down","Bas"){model.button("DOWN")};control("chevron.right","Droite"){model.button("RIGHT")}}.disabled(!model.ready)
            }
            if model.connected && model.phoneCall==nil { HStack{Button {model.button("B")}label:{Label("Retour",systemImage:"arrow.uturn.backward")}.disabled(!model.ready);Spacer();Button {model.stow()}label:{Label("Ranger",systemImage:"lock.fill")}}.buttonStyle(.bordered).padding(.horizontal,18) }
    }

    private func performBack() {
        guard model.ready else { return }
        if model.status?.camera == true { model.camera("exit") }
        else { model.button("B") }
    }

    private func handlePhoneDrag(_ v:DragGesture.Value,width:CGFloat,height:CGFloat,end:Bool) {
        guard width > 0, height > 0 else { return }
        let start = CGPoint(x:v.startLocation.x/width,y:v.startLocation.y/height)
        let point = CGPoint(x:v.location.x/width,y:v.location.y/height)
        // The edge is reserved before sending any touch-down to the game.
        if PhoneEdgeSwipe.reserves(startX:v.startLocation.x) {
            if !end {
                if edgeSwipe == nil {
                    edgeSwipe = PhoneEdgeSwipe(route:model.ready ? (model.status?.route ?? 0) : 0,
                                               camera:model.status?.camera == true)
                }
                return
            }
            defer { edgeSwipe=nil }
            guard let edge=edgeSwipe, model.ready, let status=model.status,
                  edge.matches(route:status.route,camera:status.camera == true) else { return }
            switch PhoneEdgeSwipe.outcome(dx:v.translation.width,dy:v.translation.height) {
            case .back: performBack()
            case .tap:
                // Preserve taps near the edge; never turn a failed swipe into a tap.
                if !edge.camera {
                    model.tap(start,start:start,end:false)
                    model.tap(point,start:start,end:true)
                }
            case .ignore: break
            }
            return
        }
        edgeSwipe=nil
        model.tap(point,start:start,end:end)
    }

    func control(_ icon:String,_ title:String,action:@escaping()->Void)->some View { Button(action:action){Image(systemName:icon).font(.title3).frame(width:43,height:38)}.buttonStyle(.bordered).accessibilityLabel(title) }
    var setupView:some View {
        NavigationStack {
            Form {
                Section("Appairage") {
                    TextField("http://192.168.1.32:8768",text:$address).keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                    SecureField("Jeton",text:$token).textInputAutocapitalization(.never).autocorrectionDisabled()
                    SecureField("PIN à quatre chiffres",text:$pin).keyboardType(.numberPad)
                    TextField("Ou colle le lien QR",text:$link).textInputAutocapitalization(.never).autocorrectionDisabled().onChange(of:link){_,new in proposal=try? PairLink.parse(new)}
                    if let proposal { Text("Adresse à vérifier : \(proposal.base.absoluteString)").font(.caption) }
                    Button("Appairer et connecter") { Task{await model.pair(base:address,token:token,pin:pin,link:link);if model.connected {token="";pin="";link="";setup=false}} }.disabled(model.busy || (!link.isEmpty && proposal==nil))
                    Text(model.message).font(.caption).foregroundStyle(.secondary)
                }
                Section("Connexion existante") { if let p=model.pairing { Text(p.base.absoluteString);Button("Reconnecter") {model.connect();setup=false};Button("Oublier l’appairage",role:.destructive){model.forget()} } else {Text("Aucun PC enregistré")} }
                Section("Téléphone") {
                    Toggle("Affichage immersif",isOn:$immersivePhone)
                    Text("Balaye vers la droite depuis le bord gauche du téléphone pour revenir en arrière. Le bouton ••• ouvre les commandes et les réglages.").font(.caption)
                    Toggle("Sons et sonneries",isOn:$model.soundEnabled)
                    Toggle("Vibrations",isOn:$model.vibrationEnabled)
                    Text("Les appels et les alertes sont actifs lorsque iFruit est au premier plan.").font(.caption)
                }
                Section("Confidentialité") {Text("Utilisation sur un réseau privé de confiance. La connexion HTTP locale n’est pas chiffrée. Les identifiants sont enregistrés dans le trousseau de l’iPhone. Aucune donnée ne part vers un service externe.").font(.caption) }
            }.navigationTitle("Réglages").toolbar {ToolbarItem(placement:.cancellationAction){Button("Fermer"){setup=false}}}
        }
    }
}
