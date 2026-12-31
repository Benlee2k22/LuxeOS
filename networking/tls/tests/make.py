"""Makes the certificates for the tests. Needs the package `cryptography`.

The keys protect nothing, so the one of the server is public. The one of the
authority is thrown away."""
import datetime
import ipaddress

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec

authority, server = (ec.generate_private_key(ec.SECP256R1()) for _ in range(2))
start = datetime.datetime(2026, 1, 1)


def certificate(name, key, end, names):
    issuer = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, "Luxe OS test authority")])
    subject = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, name)])
    builder = (
        x509.CertificateBuilder()
        .issuer_name(issuer)
        .subject_name(subject)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(start)
        .not_valid_after(end)
        .add_extension(x509.BasicConstraints(ca=not names, path_length=None), critical=True)
    )
    if names:
        builder = builder.add_extension(x509.SubjectAlternativeName(names), critical=False)
    return builder.sign(authority, hashes.SHA256()).public_bytes(serialization.Encoding.DER)


late, early = datetime.datetime(2125, 1, 1), datetime.datetime(2026, 2, 1)
luxe = x509.DNSName("luxe.test")
for file, contents in {
    "authority.der": certificate("Luxe OS test authority", authority, late, []),
    "good.der": certificate(
        "luxe.test", server, late, [luxe, x509.IPAddress(ipaddress.ip_address("10.0.2.2"))]
    ),
    "other.der": certificate("other.test", server, late, [x509.DNSName("other.test")]),
    "expired.der": certificate("luxe.test", server, early, [luxe]),
    "server.key": server.private_bytes(
        serialization.Encoding.DER,
        serialization.PrivateFormat.PKCS8,
        serialization.NoEncryption(),
    ),
}.items():
    open(file, "wb").write(contents)
