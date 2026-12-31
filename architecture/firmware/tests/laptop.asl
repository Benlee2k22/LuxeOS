// A laptop that exists only for tests: a battery behind an embedded controller, a
// battery with changing values, a power supply and a warm processor.
DefinitionBlock ("laptop.aml", "SSDT", 2, "LUXE", "LAPTOP", 1)
{
    Scope (\_SB)
    {
        Device (EC0)
        {
            Name (_HID, EisaId ("PNP0C09"))
            OperationRegion (ECOR, EmbeddedControl, 0, 0xFF)
            Field (ECOR, ByteAcc, NoLock, Preserve)
            {
                Offset (0x10), BCAP, 16, TEMP, 8
            }
        }
        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Method (_STA, 0) { Return (0x1F) }
            Method (_BIF, 0)
            {
                Return (Package () { One, 5000, 4000, One, 11400, 400, 200, 10, 10, "LX-1", "1", "LION", "Luxe" })
            }
            Method (_BST, 0)
            {
                Local0 = Package () { One, 1000, 0, 11000 }
                Local0 [2] = ^^EC0.BCAP
                Return (Local0)
            }
        }
        Device (BAT1)
        {
            Name (_HID, "PNP0C0A")
            Method (_STA, 0) { Return (0x0F) }
        }
        Device (AC)
        {
            Name (_HID, "ACPI0003")
            Method (_PSR, 0) { Return (Zero) }
        }
    }
    Scope (\_TZ)
    {
        ThermalZone (CPUZ) { Method (_TMP, 0) { Return (2732 + (\_SB.EC0.TEMP * 10)) } }
    }
}
