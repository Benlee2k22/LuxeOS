"""Makes the static Inter fonts from InterVariable (https://rsms.me/inter).

Usage: python3 make-inter.py InterVariable.woff2
Needs fonttools and brotli. Keeps Latin, punctuation and arrows, and writes
kerning between pairs of letters as a simple `kern` table, which is the only
kind that luxe-graphics reads.
"""
import sys

from fontTools import subset, ttLib
from fontTools.ttLib.tables._k_e_r_n import KernTable_format_0, table__k_e_r_n
from fontTools.varLib import instancer

CHARACTERS = [*range(0x20, 0x7F), *range(0xA0, 0x180), 0x2013, 0x2014, 0x2018, 0x2019, 0x201C,
              0x201D, 0x2022, 0x2026, 0x203A, 0x20AC, 0x2190, 0x2191, 0x2192, 0x2193, 0x2212, 0x221A, 0xD7]
# Pairs that matter most. All others are zero or rare.
KERNED = [chr(c) for c in range(0x21, 0x7F)]


def value(font, left, right):
    total = 0
    for lookup in kern_lookups(font):
        for table in lookup.SubTable:
            table = getattr(table, "ExtSubTable", table)
            if table.LookupType != 2 or left not in table.Coverage.glyphs:
                continue
            if table.Format == 1:
                pairs = table.PairSet[table.Coverage.glyphs.index(left)].PairValueRecord
                found = [p for p in pairs if p.SecondGlyph == right]
                if not found:
                    continue
                record = found[0].Value1
            else:
                first = table.ClassDef1.classDefs.get(left, 0)
                second = table.ClassDef2.classDefs.get(right, 0)
                record = table.Class1Record[first].Class2Record[second].Value1
            total += getattr(record, "XAdvance", 0) or 0
            break
    return total


def kern_lookups(font):
    gpos = font["GPOS"].table
    numbers = {n for f in gpos.FeatureList.FeatureRecord if f.FeatureTag == "kern"
               for n in f.Feature.LookupListIndex}
    return [gpos.LookupList.Lookup[n] for n in sorted(numbers)]


for name, weight, optical in [("Inter-Regular", 400, 14), ("Inter-Medium", 500, 14),
                              ("Inter-SemiBold", 600, 14), ("InterDisplay-Light", 230, 32)]:
    font = ttLib.TTFont(sys.argv[1])
    font = instancer.instantiateVariableFont(font, {"wght": weight, "opsz": optical})
    options = subset.Options(layout_features=["kern"], hinting=False, notdef_outline=True)
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=CHARACTERS)
    subsetter.subset(font)
    names = font.getBestCmap()
    pairs = {}
    for a in KERNED:
        for b in KERNED:
            left, right = names[ord(a)], names[ord(b)]
            if amount := value(font, left, right):
                pairs[left, right] = amount
    table = KernTable_format_0(False)
    table.coverage, table.kernTable = 1, pairs
    font["kern"] = kern = table__k_e_r_n()
    kern.version, kern.kernTables = 0, [table]
    for tag in ("GPOS", "GSUB", "GDEF", "STAT", "HVAR", "MVAR"):
        if tag in font:
            del font[tag]
    font.flavor = None
    font.save(f"{name}.ttf")
    print(name, len(pairs), "pairs")
