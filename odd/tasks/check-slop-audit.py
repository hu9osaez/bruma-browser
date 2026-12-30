#!/usr/bin/env python3
"""Compara los ID del registro con los de los cuatro TSV y falla si falta alguno."""
import csv
import pathlib
import re
import sys

DATA = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "/Users/hu9osaez/Documents/Bruma-audit-c86ec35.ca6QMN")
REGISTRY = pathlib.Path(__file__).with_name("slop-audit.md")
STATES = {"hecho", "ya corregido", "no aplica", "descartado"}
line = re.compile(r"^- ([A-Za-z0-9]+): (hecho|ya corregido|no aplica|descartado)\b")
seen = {}
for text in REGISTRY.read_text().splitlines():
    found = line.match(text)
    if found:
        seen[found.group(1)] = found.group(2)
missing = []
for name in ["bugs.tsv", "pruebas.tsv", "borrar.tsv", "simplificar.tsv"]:
    with (DATA / name).open() as file:
        for row in csv.DictReader(file, delimiter="\t"):
            if row["id"] not in seen:
                missing.append((name, row["id"]))
if missing:
    for name, id in missing:
        print(f"FALTA {name}: {id}")
    sys.exit(1)
print(f"ok: {len(seen)} ID con estado, {len(missing)} faltan")
