<p align="center">
  <img src="docs/images/icon.png" width="120" alt="iFruit Companion" />
</p>

<h1 align="center">iFruit Companion for iOS</h1>

<p align="center">
  <strong>Le téléphone de Vice City, directement dans ton iPhone.</strong><br />
  Client iOS natif et indépendant pour le mod iFruit Companion de PengVIn.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/iOS-17%2B-007AFF?style=flat-square" alt="iOS 17+" />
  <img src="https://img.shields.io/badge/SwiftUI-Native-F05138?style=flat-square" alt="Native SwiftUI" />
  <img src="https://img.shields.io/badge/PengVIn-Linux-2dd4bf?style=flat-square" alt="PengVIn on Linux" />
  <img src="https://img.shields.io/badge/iOS-v0.2.1-6fe86f?style=flat-square" alt="iOS v0.2.0" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-38bdf8?style=flat-square" alt="GPL-3.0-or-later" /></a>
</p>

<p align="center">
  <a href="https://github.com/NukaFR/gta6-ifruit-companion/tree/ios-v0.2.1/ios"><b>Code source iOS</b></a> ·
  <a href="https://github.com/NukaFR/gta6-ifruit-companion/blob/ios-v0.2.1/ios/README.md">Guide d'installation</a> ·
  <a href="https://github.com/NukaFR/gta6-ifruit-companion/actions/workflows/ios-native.yml">Builds IPA</a> ·
  <a href="https://github.com/iggut/gta6-ifruit-companion">Projet original</a>
</p>

> [!IMPORTANT]
> Version expérimentale **0.2.1** (branche séparée) : affichage immersif, menu escamotable et geste Retour, sur la base de la v0.2.0 (appels, sons et vibrations). La v0.1.1 a été validée sur iPhone réel après configuration du réseau et de Keyboard & Mouse ; la v0.2.1 reste à valider. Les fonctions du client Android original ne sont pas toutes disponibles sur iOS.

## Fonctionnalités iOS

| Fonction | État du prototype |
| --- | --- |
| Écran du téléphone en direct | Interface SwiftUI, flux JPEG natif, sans WebView. |
| Affichage immersif | Flux maximisé sans recadrage, commandes accessibles via •••. |
| Geste Retour | Balayage vers la droite depuis le bord gauche du téléphone. |
| Navigation tactile | Appuis et glissements sur les écrans compatibles, boutons directionnels, validation et retour. |
| Ouvrir et ranger iFruit | Commandes depuis l'iPhone lorsque le jeu est connecté. |
| Appareil photo | Viseur en direct, orientation par glissement, zoom, photo et selfie. |
| Appels | Appel entrant, répondre/refuser, annuler un appel sortant, raccrocher et durée communiquée par le jeu. |
| Alertes | Sonnerie, tonalités, sons de navigation et messages, vibrations natives iOS. Réglages indépendants. |
| Appairage | Lien QR ou identifiants manuels, conservés dans le trousseau iOS. |
| Sécurité des commandes | Les commandes sont limitées à l'écran courant ; les écrans non compatibles restent en lecture seule. |

**À venir / non pris en charge :** appels et notifications en arrière-plan ou écran verrouillé, transmission des voix du jeu, gyroscope, gestes multitouch, applications iFruit en paysage et saisie clavier avancée. La compatibilité avec les mods tiers et les performances réelles ne sont pas encore validées.

## Installation

### 1. Sur le PC Linux

- Installer PengVIn et le mod **iFruit Companion** depuis son navigateur de mods ou le [dépôt original](https://github.com/iggut/gta6-ifruit-companion/releases).
- Autoriser l'accès réseau local du mod et lancer le jeu.
- Ouvrir [la page d'appairage locale](http://127.0.0.1:18767/) depuis le PC. Choisir son adresse IPv4 privée.

Les appels interactifs et les sons utilisent le protocole upstream **0.8.0**. Le mod correspondant doit être installé ; la compatibilité effective reste à confirmer sur appareil réel.

### 2. Sur l'iPhone

- iPhone ARM64 avec **iOS 17 ou ultérieur**.
- Compiler ou récupérer un IPA non signé (voir le [guide iOS](https://github.com/NukaFR/gta6-ifruit-companion/blob/ios-v0.2.1/ios/README.md)). Un build réussi sur GitHub Actions permet de récupérer un artefact ; aucune release IPA publique n'est annoncée ici.
- Signer et installer l'IPA avec SideStore ou une méthode de sideload compatible.
- Connecter l'iPhone au même réseau privé que le PC et autoriser l'accès au réseau local.

### 3. Appairage

1. Générer un **nouveau QR** sur le PC pendant que le jeu tourne.
2. Copier le lien d'appairage du QR depuis l'app Appareil photo ou le lecteur de QR de l'iPhone, sans utiliser le bouton d'appairage du client web.
3. Dans **iFruit → Réglages**, coller le lien dans le champ prévu, vérifier l'adresse du PC et toucher **Appairer et connecter**.
4. Si nécessaire, saisir manuellement l'adresse du relais (ex. `http://192.168.1.20:8768`), le jeton et le PIN à quatre chiffres.

Un QR est utilisable une seule fois et expire au bout de cinq minutes. Le code et les identifiants doivent rester privés. Utiliser uniquement un réseau de confiance ; HTTP local n'est pas chiffré. Ne jamais exposer le relais directement à Internet.

## Compilation et développement

Le code de cette version se trouve sur la branche [`ios-v0.2.1`](https://github.com/NukaFR/gta6-ifruit-companion/tree/ios-v0.2.1). Xcode et XcodeGen sont nécessaires sur macOS :

```bash
git clone --branch ios-v0.2.1 https://github.com/NukaFR/gta6-ifruit-companion.git
cd gta6-ifruit-companion/ios
brew install xcodegen
xcodegen generate
open iFruitCompanion.xcodeproj
```

[Compilation IPA non signée, tests et dépannage](https://github.com/NukaFR/gta6-ifruit-companion/blob/ios-v0.2.1/ios/README.md).

## À propos du fork

Ce projet ajoute un client iOS natif à [iggut/gta6-ifruit-companion](https://github.com/iggut/gta6-ifruit-companion) et réutilise son relais existant. Les clients Android et web, ainsi que la documentation originale, restent disponibles dans le [projet upstream](https://github.com/iggut/gta6-ifruit-companion). Le code du mod et du jeu n'a pas été modifié par le client iOS.

La licence du code original et du client iOS est [GPL-3.0-or-later](LICENSE). Merci à **iggut** et aux contributeurs ; les crédits détaillés et les licences des dépendances sont dans la [documentation originale](https://github.com/iggut/gta6-ifruit-companion/blob/main/docs/development.md#credits-and-license). Projet non officiel, sans affiliation à Rockstar Games, Take-Two ou Apple.

---

**English summary:** Native SwiftUI iPhone companion for the existing PengVIn iFruit Companion mod. Version 0.1.1 adds the app icon; built locally for iOS 17+. Live phone display, scoped touch controls, basic camera controls, foreground alerts and LAN pairing are implemented. The first four unit tests passed on an iOS simulator; real-device integration with the latest relay remains unverified. Source and build instructions: [ios-native](https://github.com/NukaFR/gta6-ifruit-companion/tree/ios-v0.2.1/ios).
