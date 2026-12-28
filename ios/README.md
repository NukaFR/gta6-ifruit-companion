# iFruit Companion iOS — guide d'installation et de développement

**Version 0.2.1 expérimentale** · SwiftUI natif · iOS 17+ · GPL-3.0-or-later

Ce client fonctionne indépendamment du jeu : il communique avec le serveur iFruit Companion upstream. Aucun WebView ni modification supplémentaire des fichiers du jeu n'est nécessaire côté iOS. Les nouveaux événements d’appel et de son utilisent le protocole 0.8.0 du mod. Appairage, navigation, affichage immersif et geste Retour vérifiés sur iPhone réel ; les appels, sons, vibrations et HTTPS optionnel restent à valider.

## Télécharger

[IPA 0.2.1 non signée](https://github.com/NukaFR/gta6-ifruit-companion/releases/download/v0.2.1-ios/iFruitCompanion-v0.2.1.ipa) · [Notes de version](https://github.com/NukaFR/gta6-ifruit-companion/releases/tag/v0.2.1-ios). iOS 17+, ARM64 : signer avec SideStore ou équivalent.

## Compilation de l'IPA sur Mac

Préparer Xcode avec le SDK iOS, XcodeGen et Git. La compilation ARM64 de la version 0.2.1 a réussi avec Xcode 27.3. Depuis un nouveau checkout :

```bash
git clone --branch ios-v0.2.1 https://github.com/NukaFR/gta6-ifruit-companion.git
cd gta6-ifruit-companion/ios
brew install xcodegen
xcodegen generate
```

Pour ouvrir le projet : `open iFruitCompanion.xcodeproj`.

Pour construire un IPA non signé, dans le terminal, toujours depuis le dossier `ios` :

```bash
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
xcodebuild -project iFruitCompanion.xcodeproj \
  -scheme iFruitCompanion -configuration Release \
  -sdk iphoneos -destination 'generic/platform=iOS' \
  -derivedDataPath build CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO build

mkdir -p Payload
ditto build/Build/Products/Release-iphoneos/iFruitCompanion.app Payload/iFruitCompanion.app
zip -qry iFruitCompanion-v0.2.1-unsigned.ipa Payload
unzip -t iFruitCompanion-v0.2.1-unsigned.ipa
```

Le fichier obtenu est **non signé** : importez-le dans SideStore ou signez-le via votre méthode de sideload habituelle. Il conserve l'identifiant de bundle `fr.nukafr.ifruitcompanion` (avant éventuel ajustement par l'outil de signature). Aucun compte développeur payant n'est nécessaire pour cette compilation non signée. Les restrictions de signature de votre méthode de sideload s'appliquent ensuite.

Le [workflow GitHub Actions](https://github.com/NukaFR/gta6-ifruit-companion/actions/workflows/ios-native.yml) peut aussi générer l'artefact `iFruitCompanion-unsigned-ipa` si la compilation et les tests réussissent. Les premières tentatives hébergées ont été annulées avant compilation ; l'IPA validé a été construit localement.

## Préparer PengVIn

1. Installer le mod **iFruit Companion** dans le navigateur de mods de PengVIn sur Linux, ou suivre le [guide original](../docs/guide.md#pengvin).
2. Lancer le jeu et autoriser le réseau local.
3. Ouvrir `http://127.0.0.1:18767/` **sur le PC** et choisir l'adresse IPv4 privée du PC.
4. Générer un nouveau QR d'appairage.

Le port **18767** sert à la page de configuration locale du PC ; le relais de l'iPhone utilise normalement **8768** (ou le port indiqué par la configuration). Restreindre l'accès au relais aux appareils de confiance.

### Renderer optionnel (pages iFruit incomplètes)

Certaines pages (BuckMe, articles News, commentaires Snapmatic et applications du Phone API) nécessitent le renderer optionnel upstream. Le client iOS reçoit l'image fournie par le PC : une mise à jour iOS seule ne corrige pas ces pixels manquants.

Après installation et activation du mod, fermer le jeu et le launcher PengVIn puis, avec le compte Linux habituel (sans sudo), exécuter :

```sh
python3 "$HOME/.local/share/PengVIn/mods/ifruit-companion/renderer.py" install
```

La compilation peut prendre plusieurs minutes. Le helper conserve l'installation stock si disponible, compile une version séparée et bascule le launcher automatiquement. Relancer le launcher habituel ; aucune nouvelle IPA n'est nécessaire. Pour un emplacement non standard, utiliser le chemin réel du mod. En cas de problème, fermer le jeu et le launcher et remplacer `install` par `uninstall`. Voir les [prérequis et limites upstream](https://github.com/iggut/gta6-ifruit-companion/blob/main/pengvin/ifruit-companion/README.md#pengvin-renderer-patch). Installation vérifiée sur PengVIn 0.3.3 ; rendu des pages à confirmer en jeu.

## Appairer l'iPhone

- Mettre les deux appareils sur le même LAN privé. Autoriser iFruit à accéder au réseau local dans iOS.
- Depuis le QR, copier le lien `http://<IP-du-PC>:<port>/setup#...` dans le presse-papiers ; ne pas appairer Safari en utilisant le même code. Le client accepte aussi un lien `ifruit://pair?host=...&code=...` correctement encodé.
- Dans iFruit, ouvrir **Réglages** et coller le lien, ou saisir manuellement l'adresse du relais, le **jeton** et le **PIN à quatre chiffres** (y compris les zéros initiaux) du fichier d'appairage du serveur. Vérifier l'adresse et toucher **Appairer et connecter**.
- Ouvrir iFruit dans le jeu, ou toucher **Ouvrir iFruit** lorsque la connexion est prête. **Ranger** referme le téléphone. Les commandes de navigation deviennent disponibles lorsque le flux et l'état du serveur sont synchronisés.

Un code QR expire en cinq minutes et ne peut servir qu'une fois. Créer un nouveau code après un essai web. Le prototype accepte uniquement les adresses IPv4 privées (dont les adresses IPv4 Tailscale) et refuse les noms d'hôtes, redirections et IP publiques. HTTPS nécessite un certificat accepté par iOS ; ne pas contourner sa vérification.

## Affichage immersif et navigation

La v0.2.1 agrandit le flux en conservant ses proportions : l'en-tête et les commandes fixes disparaissent lorsque le téléphone est ouvert. Le bouton ••• en bas permet de retrouver les commandes, les réglages et Ranger. L'affichage immersif est activé par défaut, désactivable dans Réglages → Téléphone. Un balayage franc vers la droite depuis les 24 premiers points du bord gauche du téléphone déclenche Retour. Un simple appui reste tactile ; un geste vertical ou interrompu ne valide rien. Les gestes sont abandonnés si la page ou le mode caméra change.

## Fonctions et limitations

Le client implémente le flux JPEG et la navigation tactile protégée par l'identifiant de route, les boutons directionnels, les contrôles photo de base (orientation tactile, zoom, photo, selfie), les alertes en premier plan, des retours haptiques iOS simples et l'appairage sauvegardé dans Keychain. Les écrans sans route fiable sont en lecture seule. Les commandes sont envoyées via WebSocket authentifié.

La version 0.2.0 ajoute les appels interactifs en premier plan : répondre/refuser, annuler, raccrocher, état et durée du jeu. Lorsque le téléphone est rangé, le client reste à l’écoute des événements sans occuper le flux vidéo. Les huit effets sonores originaux du projet sont inclus ; les intonations et vibrations sont déclenchées par les événements authentifiés, sans répétition des anciens événements. Les deux options sont désactivables dans Réglages. Le son respecte le mode silencieux d’iOS.

Ne sont pas encore disponibles : appels et notifications système en arrière-plan/écran verrouillé, transmission des voix du jeu, gyroscope, multitouch, saisie clavier avancée et contrôle tactile des écrans iFruit en paysage. Ces fonctions existent pour certaines dans le client Android original : il ne faut pas les confondre avec celles du port iOS.

## Tests

- **0.1.0 :** quatre tests XCTest passés sur simulateur avec Xcode 27.3 (validation d'adresse, lien d'appairage, route JPEG et flux multipart).
- **0.1.1 :** compilation Release ARM64 réussie, icônes et `Assets.car` présents dans le paquet, intégrité ZIP vérifiée. Le changement est limité à l'icône et au numéro de version.
- **0.2.0 :** compilation Release ARM64 réussie. Tests dédiés aux commandes d’appel, leur expiration et la déduplication des sons.
- **0.2.1 :** compilation Release ARM64 réussie, 10 tests XCTest réussis sur simulateur (dont 3 tests de geste Retour), intégrité de l’IPA vérifiée. Appairage et navigation validés sur iPhone réel ; plein écran et geste Retour confirmés en jeu.
- **Restent à vérifier sur matériel réel :** appels, sonneries, vibrations, transition veille/vidéo, caméra, changement d'écran pendant un glissement, perte du réseau, reconnexion, coexistence avec la manette et latence.

Pour lancer les tests, choisir le simulateur iPhone dans Xcode, puis **Product → Test**.

## Confidentialité et dépannage

Si l'iPhone n'arrive pas à se connecter, vérifier le réseau local, l'adresse du relais, le port TCP 8768, l'autorisation iOS et le pare-feu du PC. Sur PengVIn, activer Keyboard & Mouse pour permettre la validation : la v0.1.1 a été testée sur iPhone réel après cette correction et l'ouverture du port local. La v0.2.1 a été validée sur iPhone réel pour le plein écran et le geste Retour. Tester le client web upstream avec **un QR distinct** pour isoler un éventuel souci côté serveur.

Les identifiants sont conservés dans le trousseau iOS ; le flux HTTP et ses identifiants ne sont pas chiffrés sur le LAN. Utiliser uniquement un réseau de confiance et **ne jamais publier les QR, jetons ou PIN**, ni rediriger le port du relais vers Internet.

## Crédits

Client iOS basé sur le protocole et les garde-fous du projet [iggut/gta6-ifruit-companion](https://github.com/iggut/gta6-ifruit-companion), sous GPL-3.0-or-later. Voir la [licence](../LICENSE) et les [crédits upstream](../docs/development.md#credits-and-license).
