// Like laptop.asl without the embedded controller, which QEMU does not have.
DefinitionBlock ("machine.aml", "SSDT", 2, "LUXE", "MACHINE", 1)
{
    Scope (\_SB)
    {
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
                Local0 [2] = 1000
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
        ThermalZone (CPUZ) { Method (_TMP, 0) { Return (2732 + 470) } }
    }
}
