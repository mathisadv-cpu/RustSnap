# RustSnap

Outil de capture d'écran pour Windows 10 et 11, écrit en Rust. Il prend la place de l'Outil Capture : un seul `.exe` de moins de 1 Mo, sans dépendance, qui se met à jour tout seul.

![L'éditeur de RustSnap](docs/editeur.png)

## Installation

Téléchargez et lancez [RustSnap-Setup.exe](https://github.com/mathisadv-cpu/RustSnap/releases/latest/download/RustSnap-Setup.exe). Aucun droit administrateur n'est nécessaire.

Pour l'utiliser sans l'installer, prenez [RustSnap.exe](https://github.com/mathisadv-cpu/RustSnap/releases/latest/download/RustSnap.exe) et répondez « Non » à la question posée au premier lancement.

La désinstallation se fait depuis « Applications installées » dans les paramètres de Windows. Les captures sont conservées.

Les exécutables ne sont pas signés : au premier lancement, SmartScreen peut afficher un avertissement (« Informations complémentaires », puis « Exécuter quand même »).

## Raccourcis

| Touches | Action |
| --- | --- |
| `Impr écran` ou `Win+Maj+S` | Capturer une zone ou une fenêtre |
| `Ctrl+Impr écran` | Capturer l'écran où se trouve la souris |
| `Alt+Impr écran` | Capturer la fenêtre active |

Pendant la sélection, cliquez sur une fenêtre pour la prendre entière ou glissez pour tracer une zone. Ensuite :

| Touches | Action |
| --- | --- |
| `Entrée`, `Ctrl+C` ou double-clic | Copier |
| `Ctrl+S` / `Ctrl+Maj+S` | Enregistrer / Enregistrer sous |
| `P` `M` `L` `F` `R` `E` `T` `N` `B` | Stylo, surligneur, ligne, flèche, rectangle, ellipse, texte, numéro, masquer |
| Molette | Épaisseur |
| `Maj` en traçant | Lignes droites, carrés, cercles |
| Flèches du clavier | Déplacer la sélection |
| `Ctrl+Z` / `Ctrl+Y` | Annuler / Rétablir |
| `Échap` | Fermer |

Les captures vont dans `Images\RustSnap`. Les réglages sont dans le menu de l'icône, près de l'horloge.

L'outil « masquer » pixellise la zone. Pour un mot de passe ou un numéro de carte, recadrez plutôt l'image : une mosaïque peut parfois être devinée.

## Mises à jour

RustSnap consulte les releases de ce dépôt au démarrage puis toutes les 6 heures. Il télécharge la nouvelle version en HTTPS, vérifie son empreinte SHA-256, la met en place et redémarre, jamais pendant une capture. C'est désactivable dans le menu. Aucune autre connexion n'est faite.

## Développement

```powershell
cargo test
cargo build --release
ISCC.exe installer\rustsnap.iss   # installateur, avec Inno Setup 6
```

Pour publier une version, changez `version` dans `Cargo.toml`, validez, puis poussez le tag correspondant. GitHub Actions compile l'application et l'installateur, puis publie la release :

```powershell
git tag v1.2.0
git push origin main v1.2.0
```

Licence MIT.
