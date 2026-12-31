# RustSnap

Outil de capture d'écran pour Windows 10 et 11, écrit en Rust. Il reprend l'interface et les fonctions de l'Outil Capture de Windows 11 et le remplace : un seul `.exe` de 1,4 Mo, sans dépendance, qui se met à jour tout seul. Projet indépendant, sans lien avec Microsoft.

![L'éditeur de RustSnap](docs/editeur.png)

## RustSnap face à l'Outil Capture de Windows

| | RustSnap 2.1.0 | Outil Capture 11.2607.23.0 | Écart |
| --- | --- | --- | --- |
| **Espace disque** | **1,4 Mo** | 585,5 Mo | 584 Mo de moins |
| Mémoire, fenêtre ouverte | **4,6 Mo** | 36,7 Mo | 8 fois moins |
| Mémoire, avec une capture de 1600 × 900 | **30 Mo** | 61 Mo | 2 fois moins |
| Mémoire, fenêtre fermée | 1,7 Mo | **0 Mo** | RustSnap reste prêt en arrière-plan |

Mesuré le 31 décembre 2026 sur un même PC sous Windows 11 (build 26300). La mémoire est la plage de travail privée, celle qu'affiche le Gestionnaire des tâches. L'espace disque est la taille du dossier de chaque application, sans les composants que l'Outil Capture partage avec d'autres (Windows App Runtime, WinUI).

Pour retirer l'Outil Capture une fois RustSnap installé, dans PowerShell :

```powershell
Get-AppxPackage Microsoft.ScreenSketch | Remove-AppxPackage
```

Il se réinstalle depuis le [Microsoft Store](https://apps.microsoft.com/detail/9mz95kl8mr0l).

## Installation

Téléchargez et lancez [RustSnap-Setup.exe](https://github.com/mathisadv-cpu/RustSnap/releases/latest/download/RustSnap-Setup.exe). Aucun droit administrateur n'est nécessaire.

Pour l'utiliser sans l'installer, prenez [RustSnap.exe](https://github.com/mathisadv-cpu/RustSnap/releases/latest/download/RustSnap.exe) et répondez « Non » à la question posée au premier lancement.

La désinstallation se fait depuis « Applications installées » dans les paramètres de Windows. Les captures sont conservées.

Les exécutables ne sont pas signés : au premier lancement, SmartScreen peut afficher un avertissement (« Informations complémentaires », puis « Exécuter quand même »).

## Raccourcis

Tous se changent dans les Paramètres, section « Raccourcis » : cliquez sur « Modifier », puis appuyez sur les touches voulues. Voici ceux d'origine.

| Touches | Action |
| --- | --- |
| `Impr écran` ou `Win+Maj+S` | Ouvrir la barre de capture |
| `Ctrl+Impr écran` | Capturer l'écran où se trouve la souris |
| `Alt+Impr écran` | Capturer la fenêtre active |
| `Win+Maj+R` | Enregistrer l'écran, ou arrêter l'enregistrement |
| `Win+Maj+T` | Extraire le texte d'une zone |
| `Win+Maj+I` | Détecter une image et la capturer |

![La barre de capture](docs/barre.png)

De gauche à droite : capture ou vidéo, zone (rectangle, fenêtre, plein écran, forme libre), annotation rapide, sélecteur de couleur, extracteur de texte, détecteur d'image, fermer.

La capture est copiée et enregistrée dans `Images\Screenshots` (« Captures d'écran »), les vidéos dans `Vidéos\Enregistrements d’écran`. Cliquez sur la notification pour annoter.

## Détecteur d'image

Passez la souris sur une photo, une case de manga ou une vignette : RustSnap l'entoure, et un clic la capture sans le reste de la page. La molette élargit ou resserre le cadre (la carte, la planche entière). On peut aussi tracer un cadre à la main.

L'analyse se fait sur l'ordinateur, sans modèle d'IA : elle suit les bords réels des pixels. Elle ne trouve que des images rectangulaires, et rate celles qui se fondent dans la page (fond transparent ou de la même couleur) ou qu'un autre élément recouvre.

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

RustSnap consulte les releases de ce dépôt au démarrage puis toutes les heures. Il télécharge la nouvelle version en HTTPS, vérifie son empreinte SHA-256, la met en place et redémarre, jamais pendant une capture ni tant qu'une fenêtre est utilisée. Pour ne pas attendre : clic droit sur l'icône, « Rechercher une mise à jour ». L'automatisme est désactivable dans les paramètres. La seule autre connexion est la recherche visuelle, qui envoie l'image à Bing quand vous la demandez.

## Développement

```powershell
cargo test
cargo build --release
ISCC.exe installer\rustsnap.iss   # installateur, avec Inno Setup 6
```

Pour publier une version, changez `version` dans `Cargo.toml`, validez, puis poussez le tag correspondant. GitHub Actions compile l'application et l'installateur, puis publie la release :

```powershell
git tag v2.3.2
git push origin main v2.3.2
```

Licence MIT. Les icônes viennent de [Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons) de Microsoft, aussi sous licence MIT ([texte](assets/LICENCE-fluent.txt)).
