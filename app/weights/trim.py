#!/usr/bin/env python3
"""Cuts a tag-role settings file down to what the app carries.

    app/weights/trim.py <settings as made> <name> <sha256 of the weights>   (prints the trimmed file)

The settings file is written where the weights are made and holds more than
the app reads. What is printed keeps the model's name, the checksum of its
weights, the classes in the model's order, the rule for "protective" and the
two cuts, and nothing else: `display_cut`, which a view shows from, and
`strict_cut`, which is stricter. It is refused, and nothing is printed, when
the file is for another model or other weights, or when a kept value is not
what it should be. fetch.sh runs this; only the standard library is used.

Where the weights are made the stricter cut is filed under the measure it
was chosen by; here it gets the name the app reads. A file that was cut down
before, with either name, is read too and comes out with the app's name.
"""
import json
import sys

CLASSES = ["permissive", "interlock", "trip", "bypass", "other"]


def cut(value, what):
    if isinstance(value, bool) or not isinstance(value, (int, float)) or not 0 < value <= 1:
        raise SystemExit(f"trim.py: the settings give no usable {what}")
    return value


def strict_cut(made):
    """The stricter cut of a settings file: as made, or as cut down before."""
    cuts = made.get("cuts")
    chosen_by = cuts.get("precision_95") if isinstance(cuts, dict) else None
    as_made = chosen_by.get("protective_at_least") if isinstance(chosen_by, dict) else None
    return cut(made.get("strict_cut") if as_made is None else as_made, "stricter cut")


def main():
    if len(sys.argv) != 4:
        raise SystemExit("usage: trim.py <settings> <name> <sha256>")
    path, name, sha256 = sys.argv[1:]
    with open(path, encoding="utf-8") as file:
        made = json.load(file)
    if not isinstance(made, dict):
        raise SystemExit("trim.py: the settings are not a settings file")
    if made.get("name") != name:
        raise SystemExit(f"trim.py: the settings are not those of {name}")
    if made.get("sha256") != sha256:
        raise SystemExit("trim.py: the settings are for other weights")
    outputs = made.get("outputs")
    if not isinstance(outputs, dict) or outputs.get("classes") != CLASSES:
        raise SystemExit("trim.py: the settings name other classes than the five the app reads")
    rule = made.get("protective")
    if not isinstance(rule, dict) or not all(isinstance(rule.get(key), str) for key in ("computed_as", "show_when")):
        raise SystemExit("trim.py: the settings do not say how protective is computed")
    trimmed = {
        "name": name,
        "sha256": sha256,
        "outputs": {"classes": CLASSES},
        "protective": {"computed_as": rule["computed_as"], "show_when": rule["show_when"]},
        "display_cut": cut(made.get("display_cut"), "cut"),
        "strict_cut": strict_cut(made),
    }
    print(json.dumps(trimmed, indent=1))


if __name__ == "__main__":
    main()
