"""Génère `assets/quests.json` et `assets/quest-icons/` depuis le référentiel des quêtes.

Usage :
    python tools/quetes/generer.py <dossier du référentiel>

Le dossier source contient `quest.json` (une entrée par quête ou exploit : id, nom par langue,
type, catégories, icône, disponibilité sur wakassets) et `quest-icons/<iconId>.png`, les icônes
que wakassets ne sert pas. Le fichier produit ne garde que le français, une entrée par ligne pour
des diffs lisibles :

    [id, "nom", "type", iconId ou null, "Catégorie › Sous-catégorie", drapeaux]

`drapeaux` : bit 0 = icône embarquée (`assets/quest-icons/`), bit 1 = cachée dans le jeu.
La racine « Quêtes » des catégories est omise. Les noms et catégories gabarits du jeu (`[#almanachName]`) sont remplacés : le nom par la
dernière catégorie lisible (« Almanax »), les catégories gabarits sont omises.
"""

import json
import os
import shutil
import sys

KINDS = {"main", "secondary", "repeatable", "event", "epic", "exploit"}


def readable(text):
    return text and not text.startswith("[#")


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    source = sys.argv[1]
    root = os.path.normpath(os.path.join(os.path.dirname(__file__), "..", ".."))
    with open(os.path.join(source, "quest.json"), encoding="utf-8") as handle:
        quests = json.load(handle)

    local_dir = os.path.join(source, "quest-icons")
    local = {int(name[:-4]) for name in os.listdir(local_dir) if name.endswith(".png")}

    lines = []
    for quest in sorted(quests, key=lambda q: q["id"]):
        kind = quest["type"]
        if kind not in KINDS:
            sys.exit(f"type inconnu : {kind} (quête {quest['id']})")
        categories = [c["fr"] for c in quest.get("categories") or [] if readable(c.get("fr"))]
        # La racine « Quêtes » coiffe presque tout : elle n'apprend rien au joueur.
        if len(categories) > 1 and categories[0] == "Quêtes":
            categories = categories[1:]
        name = quest["fr"]
        if not readable(name):
            name = categories[-1] if categories else f"Quête {quest['id']}"
        icon = quest.get("iconId")
        flags = 0
        if icon is not None and not quest.get("wakassets_available", True):
            if icon in local:
                flags |= 1
            else:
                icon = None
        if quest.get("hidden"):
            flags |= 2
        entry = [quest["id"], name, kind, icon, " › ".join(categories), flags]
        lines.append(json.dumps(entry, ensure_ascii=False, separators=(",", ":")))

    target = os.path.join(root, "assets", "quests.json")
    with open(target, "w", encoding="utf-8", newline="\n") as handle:
        handle.write("[\n" + ",\n".join(lines) + "\n]\n")

    icons = os.path.join(root, "assets", "quest-icons")
    os.makedirs(icons, exist_ok=True)
    for icon in sorted(local):
        shutil.copyfile(os.path.join(local_dir, f"{icon}.png"), os.path.join(icons, f"{icon}.png"))
    print(f"{len(lines)} quêtes, {len(local)} icônes embarquées")


if __name__ == "__main__":
    main()
