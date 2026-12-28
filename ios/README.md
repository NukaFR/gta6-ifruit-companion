# iFruit Companion iOS (prototype)

Client SwiftUI natif GPL-3.0-or-later, basé sur le protocole iFruit Companion 0.7.0 (iggut). Aucun asset du jeu, aucun WebView, aucun changement des fichiers de jeu. Compatible en théorie avec PengVIn 0.3.3 et le mod upstream 0.7.0. **Prototype non compilé/testé sur iOS à ce stade.**

## Installation sur iPhone

Le workflow GitHub Actions `Build iFruit iOS` peut compiler sur macOS et produire une IPA non signée, seulement si les tests préalables passent. Télécharge l'artefact, extrait l'IPA, puis signe-la avec SideStore. En local Mac : installe Xcode et XcodeGen (`brew install xcodegen`), puis `cd ios && xcodegen generate` et ouvre le projet.

## Utilisation

Sur CachyOS, installe d'abord le mod upstream officiel iFruit Companion 0.7.0 depuis Mods → Browse de PengVIn. Autorise son accès réseau uniquement sur ton LAN. Lance le jeu. Sur iPhone, ouvre l'application et saisis la véritable IP locale, le token et le PIN du mod, ou copie le lien QR `/setup#...` dans les réglages. Le lien iFruit `ifruit://pair?...` ouvre également le client. Vérifie l'adresse avant de confirmer l'appairage. Ne partage jamais le QR, le jeton ou le PIN. Ne transfère pas le port 8768 sur Internet.

## Périmètre v0.1

- Interface SwiftUI, appairage local, stockage Keychain, flux JPEG du téléphone et commandes tactiles scellées au numéro de route, navigation, caméra de base, alertes en premier plan.
- Client séparé du serveur; aucun changement au runtime PengVIn. Le MVP ne prend pas en charge les appels interactifs en veille, le gyro, les gestes multitouch, les notifications système en arrière-plan, les apps paysages ou la saisie clavier avancée. Les écrans sans route fiable sont en lecture seule. Pas de garantie pour des mods tiers. Pas de promesse de performances avant essai réel.
- Protocole HTTP local de l'upstream : les identifiants et images ne sont pas chiffrés sur le LAN; réseau privé de confiance uniquement. L'app refuse les hôtes publics et les redirections. HTTPS peut être utilisé si le serveur fournit un certificat valide. Les commandes utilisent WebSocket authentifié, tandis que le statut de secours et la vidéo restent en HTTP. La fermeture de la connexion libère les contacts côté serveur.

## Tests à exécuter

Tests XCTest pour l'appairage, les routes JPEG, le découpage du flux et la garde sur la route. Sur matériel : appairage, ouverture/rangement, navigation et changement d'écran pendant glisser, paysage, perte du réseau, reconnexion, non-interférence avec la DualSense, mesures FPS / latence sur les mêmes scènes. Ne pas publier de build comme testé avant ces essais.

Crédits : [iggut/gta6-ifruit-companion](https://github.com/iggut/gta6-ifruit-companion), licence GPL-3.0-or-later ; les références au protocole et aux garde-fous viennent de l'implémentation Android upstream. Voir LICENSE du dépôt.

Ce prototype a été développé pour le protocole 0.7.0. La compatibilité avec le serveur 0.8.0 (dont le mode HTTPS optionnel) reste à vérifier sur appareil. Utilisez le mode HTTP uniquement sur le réseau privé de confiance.
