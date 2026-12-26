# RustSnap

Outil de capture d'écran pour Windows 10 et 11, écrit en Rust. Il reprend l'interface et les fonctions de l'Outil Capture de Windows 11 et le remplace : un seul `.exe` d'environ 1 Mo, sans dépendance, qui se met à jour tout seul. Projet indépendant, sans lien avec Microsoft.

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
| `Win+Maj+R` | Enregistrer l'écran, ou arrêter l'enregistrement |
| `Win+Maj+T` | Extraire le texte d'une zone |

![La barre de capture](docs/barre.png)

De gauche à droite : capture ou vidéo, zone (rectangle, fenêtre, plein écran, forme libre), annotation rapide, sélecteur de couleur, extracteur de texte, fermer.

La capture est copiée et enregistrée dans `Images\Screenshots` (« Captures d'écran »), les vidéos dans `Vidéos\Enregistrements d’écran`. Cliquez sur la notification pour annoter.

## Annotation rapide

Avec `Ctrl+E`, la sélection reste à l'écran : ajustez-la, annotez, puis capturez, enregistrez, copiez ou partagez.

![L'annotation rapide](docs/annotation.png)

## Fenêtre principale

- **Annoter** : stylo, surligneur, gomme, formes, émojis, rognage. Un second clic sur un outil ouvre ses couleurs et sa taille. Une forme posée se déplace et se redimensionne.
- **Texte** : copie du texte ou d'un tableau, masquage des adresses e-mail et des numéros de téléphone par un rectangle opaque. La reconnaissance se fait sur l'ordinateur.
- **Vidéo** : lecture, découpage, export en GIF (30 premières secondes).
- **Envoyer** : partager, imprimer, ouvrir dans Paint, recherche visuelle avec Bing.

| Touches | Action |
| --- | --- |
| `Ctrl+N` / `Ctrl+O` | Nouvelle capture / Ouvrir un fichier |
| `Ctrl+S` / `Ctrl+C` / `Ctrl+P` | Enregistrer sous / Copier / Imprimer |
| `Ctrl+Z` / `Ctrl+Y` | Annuler / Rétablir |
| `Ctrl+molette` / `Ctrl+0` | Zoomer / Ajuster à la fenêtre |
| `Maj` en traçant | Lignes droites, carrés, cercles |
| `Suppr` | Retirer la forme sélectionnée |

## Mises à jour

RustSnap consulte les releases de ce dépôt au démarrage puis toutes les 6 heures. Il télécharge la nouvelle version en HTTPS, vérifie son empreinte SHA-256, la met en place et redémarre, jamais pendant une capture ni quand une fenêtre est ouverte. C'est désactivable dans les paramètres. La seule autre connexion est la recherche visuelle, qui envoie l'image à Bing quand vous la demandez.

## Développement

```powershell
cargo test
cargo build --release
ISCC.exe installer\rustsnap.iss   # installateur, avec Inno Setup 6
```

Pour publier une version, changez `version` dans `Cargo.toml`, validez, puis poussez le tag correspondant. GitHub Actions compile l'application et l'installateur, puis publie la release :

```powershell
git tag v2.0.1
git push origin main v2.0.1
```

Licence MIT.
