# RustSnap

Outil de capture d'écran pour Windows 10 et 11, écrit en Rust. Il reprend l'interface de l'Outil Capture et le remplace : un seul `.exe` de moins de 1 Mo, sans dépendance, qui se met à jour tout seul.

![L'éditeur de RustSnap](docs/editeur.png)

## Installation

Téléchargez et lancez [RustSnap-Setup.exe](https://github.com/mathisadv-cpu/RustSnap/releases/latest/download/RustSnap-Setup.exe). Aucun droit administrateur n'est nécessaire.

Pour l'utiliser sans l'installer, prenez [RustSnap.exe](https://github.com/mathisadv-cpu/RustSnap/releases/latest/download/RustSnap.exe) et répondez « Non » à la question posée au premier lancement.

La désinstallation se fait depuis « Applications installées » dans les paramètres de Windows. Les captures sont conservées.

Les exécutables ne sont pas signés : au premier lancement, SmartScreen peut afficher un avertissement (« Informations complémentaires », puis « Exécuter quand même »).

## Raccourcis

| Touches | Action |
| --- | --- |
| `Impr écran` ou `Win+Maj+S` | Ouvrir la barre de capture |
| `Ctrl+Impr écran` | Capturer l'écran où se trouve la souris |
| `Alt+Impr écran` | Capturer la fenêtre active |

![La barre de capture](docs/barre.png)

La barre en haut de l'écran propose quatre modes : rectangle, fenêtre, plein écran et forme libre. `Échap` annule. La capture est copiée et enregistrée dans `Images\RustSnap` ; cliquez sur la notification pour l'annoter.

## Fenêtre principale

Ouvrez RustSnap depuis le menu Démarrer pour lancer une capture avec « Nouveau », choisir le mode ou un délai de 3, 5 ou 10 secondes. L'image s'affiche ensuite dans la fenêtre :

| Touches | Action |
| --- | --- |
| `P` `M` `G` `T` `N` `B` | Stylo, surligneur, gomme, texte, numéro, masquer |
| `L` `F` `R` `E` | Ligne, flèche, rectangle, ellipse |
| `Maj` en traçant | Lignes droites, carrés, cercles |
| `Ctrl+molette` / `Ctrl+0` | Zoomer / Ajuster à la fenêtre |
| `Ctrl+Z` / `Ctrl+Y` | Annuler / Rétablir |
| `Ctrl+C` / `Ctrl+S` | Copier / Enregistrer sous |
| `Ctrl+N` | Nouvelle capture |

Un second clic sur un outil ouvre le choix de la couleur et de l'épaisseur. Les réglages sont dans le menu « … » et dans celui de l'icône, près de l'horloge.

L'outil « masquer » pixellise la zone. Pour un mot de passe ou un numéro de carte, recadrez plutôt l'image : une mosaïque peut parfois être devinée.

## Mises à jour

RustSnap consulte les releases de ce dépôt au démarrage puis toutes les 6 heures. Il télécharge la nouvelle version en HTTPS, vérifie son empreinte SHA-256, la met en place et redémarre, jamais pendant une capture ni quand une fenêtre est ouverte. C'est désactivable dans le menu. Aucune autre connexion n'est faite.

## Développement

```powershell
cargo test
cargo build --release
ISCC.exe installer\rustsnap.iss   # installateur, avec Inno Setup 6
```

Pour publier une version, changez `version` dans `Cargo.toml`, validez, puis poussez le tag correspondant. GitHub Actions compile l'application et l'installateur, puis publie la release :

```powershell
git tag v1.3.0
git push origin main v1.3.0
```

Licence MIT.
