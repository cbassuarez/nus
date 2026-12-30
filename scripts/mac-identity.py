"""Select only the configured Developer ID Application in the release keychain."""
import os
import re
import subprocess
import sys


def resolve(configured, identities):
    expected = configured.strip()
    identities = re.findall(r'^\s*\d+\)\s+([a-fA-F0-9]{40})\s+"(Developer ID Application: [^"]+)"', identities, re.M)
    if not identities:
        raise ValueError("The imported keychain has no valid Developer ID Application identity. Check the certificate, private key and intermediate chain.")
    matches = {fingerprint.upper() for fingerprint, name in identities
               if expected.upper() == fingerprint.upper() or expected == name}
    if len(matches) != 1:
        raise ValueError("MACOS_SIGN_IDENTITY must match exactly one imported Developer ID Application name or SHA-1 fingerprint.")
    return matches.pop()


if __name__ == "__main__":
    valid = subprocess.check_output(
        ["security", "find-identity", "-v", "-p", "codesigning", sys.argv[1]], text=True)
    try:
        print(resolve(os.environ["MACOS_SIGN_IDENTITY"], valid))
    except ValueError as error:
        sys.exit(str(error))
