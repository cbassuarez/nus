#!/usr/bin/env python3
"""Assemble a complete, immutable release from verified matrix artifacts."""
import argparse
import json
import re
from pathlib import Path
import subprocess

import importlib.util
spec = importlib.util.spec_from_file_location('package_release', Path(__file__).with_name('package-release.py'))
package = importlib.util.module_from_spec(spec)
spec.loader.exec_module(package)

support_spec = importlib.util.spec_from_file_location('release_support', Path(__file__).with_name('release-support.py'))
support = importlib.util.module_from_spec(support_spec)
support_spec.loader.exec_module(support)

def main():
    p=argparse.ArgumentParser()
    p.add_argument('--tag',required=True)
    p.add_argument('--revision',required=True)
    p.add_argument('--targets',default=','.join(sorted(package.TARGETS)))
    p.add_argument('--directory',type=Path,default=Path('dist/release'))
    p.add_argument('--support-policy',type=Path,default=package.ROOT/'release-support.json')
    args=p.parse_args()
    if not re.fullmatch(r'v\d+\.\d+\.\d+(?:-(?:preview|rc)\.\d+)?', args.tag):
        raise ValueError('Expected vX.Y.Z, vX.Y.Z-rc.N or vX.Y.Z-preview.N')
    # A release candidate is published on the preview channel (and as a
    # GitHub pre-release), under stable's requirements.
    channel='preview' if '-' in args.tag else 'stable'
    targets=set(args.targets.split(','))
    if not targets or not targets <= package.TARGETS: raise ValueError('Unknown release targets')
    if '-preview.' not in args.tag and targets != package.TARGETS: raise ValueError('A release candidate or stable requires every platform')
    entries=[]
    for target in sorted(targets):
        entry=json.loads((args.directory/f'{target}.json').read_text())
        archive=args.directory/entry['name']
        if entry['version'] != args.tag or entry['target'] != target or archive.name != entry['name'] or entry['channel'] != channel:
            raise ValueError('Mixed release artifacts')
        if archive.stat().st_size != entry['size'] or package.digest(archive) != entry['sha256']:
            raise ValueError(f'Invalid archive: {archive.name}')
        required_signing={'macos-arm64':'notarized','windows-x86_64':'authenticode','linux-x86_64':'checksum'}
        if '-preview.' not in args.tag and entry['signing'] != required_signing[target]:
            raise ValueError('A stable or release-candidate desktop package is not signed')
        # The installer rides on its platform's record, so an updater that
        # picks the first asset for its target still finds the portable package.
        installer=entry.get('installer')
        if installer is None and '-preview.' not in args.tag and target == 'windows-x86_64':
            raise ValueError('A stable or release-candidate Windows release requires its installer')
        if installer is not None:
            setup=args.directory/installer['name']
            if installer['name'] != f'{archive.name.removesuffix(".zip")}-setup.exe' or entry['signing'] != 'authenticode':
                raise ValueError('Mixed release artifacts')
            if setup.stat().st_size != installer['size'] or package.digest(setup) != installer['sha256']:
                raise ValueError(f'Invalid installer: {setup.name}')
        for system in entry.get('packages',[]):
            path=args.directory/system['name']
            if not system['name'].endswith('.deb') or path.stat().st_size != system['size'] or package.digest(path) != system['sha256']:
                raise ValueError(f'Invalid package: {system["name"]}')
        entries.append(entry)
    files=[f for e in entries for f in [e, e.get('installer'), *e.get('packages',[])] if f]
    # GitHub serves an asset under a rewritten name when it holds other characters
    # (a Debian `~` becomes `.`), and the records would then name a missing file.
    for f in files:
        if not re.fullmatch(r'[A-Za-z0-9._+-]+', f['name']): raise ValueError(f'GitHub would rename the asset {f["name"]}')
    maintenance=support.evaluate(json.loads(args.support_policy.read_text()),args.tag)
    manifest={'state':'active','maintenance':maintenance,'schema':1,'version':args.tag,'revision':args.revision,'channel':entries[0]['channel'],'assets':entries}
    (args.directory/'release.json').write_text(json.dumps(manifest,indent=2)+'\n')
    (args.directory/'SHA256SUMS.txt').write_text(''.join(f'{f["sha256"]}  {f["name"]}\n' for f in files))
    notes=args.directory/'notes.md'
    lines=[f'nus {args.tag}', '', 'A terminal, browser and workspace in one application.', '', f'Channel: **{manifest["channel"]}** · Source: `{args.revision}`']
    candidate=package.ROOT/'docs/releases'/f'{args.tag}.md'
    if candidate.is_file():
        # Only the deliberately short summary is copied. The complete document
        # keeps its relative links in GitHub, pinned to the released revision.
        summary=re.search(r'^## Release summary\s*\n(.*?)(?=^## |\Z)',candidate.read_text(),re.M|re.S)
        if summary:
            bullets=[line for line in summary[1].strip().splitlines() if line.startswith('- ')]
            if bullets: lines += ['', '## Changes', '', *bullets]
        url=f'https://github.com/cbassuarez/nus/blob/{args.revision}/docs/releases/{args.tag}.md'
        label='Release notes' if channel=='stable' else 'Candidate review notes'
        lines += ['', f'[{label}, compatibility and known limitations]({url})']
    lines += ['', '## Downloads', '', '| Package | Signing |', '| --- | --- |']
    lines.extend(f'| {e["target"]}{" (installer)" if e.get("installer") else ""}{" (.deb)" if e.get("packages") else ""} | {e["signing"]} |' for e in entries)
    omitted=sorted(package.TARGETS-targets)
    if omitted: lines += ['', 'Not included in this preview: '+', '.join(omitted)+'. These packages remain unavailable until their platform checks and signing setup are complete.']
    linux_install='curl -fsSL https://cbassuarez.com/nus.dev/install.sh | '+('NUS_CHANNEL=preview sh' if channel=='preview' else 'sh')
    signing_note='The macOS app is notarized. The Windows app and installer are Authenticode-signed. Verify the Linux packages against SHA256SUMS.txt.'
    if '-rc.' in args.tag:
        signing_note=f"This is a release candidate for nus {args.tag[1:].split('-')[0]} on the preview channel. Preview installations update to it. "+signing_note
    elif channel=='preview':
        signing_note='Preview builds are for early testing. Check the signing column for this build’s status.'
    if any(e.get('installer') for e in entries):
        lines += ['', 'On Windows, download the -setup.exe installer and run it. The ZIP beside it is for in-app updates.']
    if 'macos-arm64' in targets:
        lines += ['', 'On macOS, unzip the complete package and move nus.app to Applications.']
    if 'linux-x86_64' in targets:
        lines += ['', 'On Linux, run `'+linux_install+'` or download the .deb or archive below. See README.txt in the archive for runtime dependencies.']
    lines += ['', signing_note,
              '', 'Verify the archive against SHA256SUMS.txt. Release metadata and hashes are also in release.json.',
              '', '[Downloads and installation](https://cbassuarez.com/nus.dev/download/)',
              '[Changes](https://github.com/cbassuarez/nus/commits/'+args.revision+')']
    # The public API returns release notes without a second cross-origin asset
    # request. Keep the same verified metadata available to the download page.
    lines += ['', '<!-- nus-release:'+json.dumps(manifest,separators=(',',':'))+' -->']
    notes.write_text('\n'.join(lines)+'\n')
    # Draft first: a failed upload cannot expose a half-published release.
    existing=subprocess.run(['gh','release','view',args.tag,'--json','isDraft'],capture_output=True,text=True)
    if existing.returncode == 0:
        if not json.loads(existing.stdout)['isDraft']: raise ValueError('Published releases are immutable; choose a new preview number')
        subprocess.run(['gh','release','edit',args.tag,'--notes-file',str(notes)],check=True)
    else:
        command=['gh','release','create',args.tag,'--target',args.revision,'--title',f'nus {args.tag}','--draft','--notes-file',str(notes)]
        if manifest['channel']=='preview': command.append('--prerelease')
        subprocess.run(command,check=True)
    assets=[str(args.directory/f['name']) for f in files]+[str(args.directory/'release.json'),str(args.directory/'SHA256SUMS.txt')]
    subprocess.run(['gh','release','upload',args.tag,*assets,'--clobber'],check=True)
    subprocess.run(['gh','release','edit',args.tag,'--draft=false','--latest='+('true' if maintenance['latest'] else 'false')],check=True)

if __name__=='__main__': main()
