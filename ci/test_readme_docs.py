#!/usr/bin/env python3
"""Keep the English/Japanese front doors and the installer pin in sync."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
INSTALLER = re.compile(
    r'https://raw\.githubusercontent\.com/nekomario28/melba-wrapper-bootstrap/([^/]+)/install\.sh'
)


def read(name):
    return (ROOT / name).read_text()


class ReadmeDocs(unittest.TestCase):
    def test_language_links(self):
        self.assertTrue('[日本語](README.ja.md)' in read('README.md') or 'href="README.ja.md"' in read('README.md'))
        self.assertIn('[English](README.md)', read('README.ja.md'))

    def test_installer_pin_is_a_tag_and_matches_both_languages(self):
        # The install details live in docs/installation.md; the front READMEs
        # may link there without duplicating the external command.
        source = read('docs/installation.md')
        tags = set(INSTALLER.findall(source))
        self.assertEqual(len(tags), 1)
        tag = next(iter(tags))
        self.assertNotIn(tag, ('main', 'master', 'HEAD'))
        self.assertRegex(tag, r'^v\d')
        for name in ('README.md', 'README.ja.md'):
            found = set(INSTALLER.findall(read(name)))
            self.assertTrue(not found or found == tags, name)

    def test_documented_catalogs_match_the_bundled_po_files(self):
        bundled = {p.stem for p in (ROOT / 'crates/melba/assets/i18n').glob('*.po')}
        text = read('docs/development.md')
        self.assertIn('docs/development.md', read('README.md'))
        documented = set(re.findall(r'\b(?:de-DE|es|fr|it|ja|ko|nl|pl|pt-BR|pt-PT|ru|sv|tr|uk|zh-Hans|zh-Hant)\b', text))
        self.assertEqual(documented, bundled)

    def test_local_document_links_resolve(self):
        def github_anchors(path: Path) -> set[str]:
            anchors: set[str] = set()
            seen: dict[str, int] = {}
            in_fence = False
            for line in path.read_text(encoding='utf-8').splitlines():
                stripped = line.strip()
                if stripped.startswith('```'):
                    in_fence = not in_fence
                    continue
                if in_fence:
                    continue
                m = re.match(r'^#{1,6}\s+(.+?)\s*#*\s*$', line)
                if not m:
                    continue
                heading = re.sub(r'\[([^\]]+)\]\([^)]+\)', r'\1', m.group(1))
                heading = heading.replace('`', '').strip().lower()
                slug = re.sub(r'[^\w\s-]', '', heading, flags=re.UNICODE)
                slug = re.sub(r'\s+', '-', slug)
                count = seen.get(slug, 0)
                seen[slug] = count + 1
                anchors.add(slug if count == 0 else f'{slug}-{count}')
            return anchors

        documents = (
            'README.md', 'README.ja.md', 'PUBLICATION.md',
            'docs/installation.md', 'docs/audio.md',
            'docs/first-run.md', 'docs/first-run.ja.md',
            'docs/authentication.md', 'docs/updates.md',
            'docs/integrations.md', 'docs/development.md',
            'docs/security.md', 'docs/environment.md', 'SECURITY.md',
            'CONTRIBUTING.md', 'AGENTS.md',
            'crates/melba/PACKAGING.md', 'crates/melba/README.md',
            'crates/melba-tui/README.md',
            'specs/README.md',
        )
        anchor_cache: dict[Path, set[str]] = {}
        for name in documents:
            for link in re.findall(r'\]\(([^)]+)\)', read(name)):
                if link.startswith(('https://', 'http://', 'mailto:')):
                    continue
                target, _, fragment = link.partition('#')
                resolved = (ROOT / name).parent / target if target else (ROOT / name)
                self.assertTrue(
                    resolved.exists(),
                    f'{name}: broken local link to {link}',
                )
                if fragment and resolved.is_file() and resolved.suffix.lower() == '.md':
                    key = resolved.resolve()
                    if key not in anchor_cache:
                        anchor_cache[key] = github_anchors(key)
                    self.assertIn(
                        fragment,
                        anchor_cache[key],
                        f'{name}: broken anchor #{fragment} in {link}',
                    )

    def test_agent_release_guidance_uses_the_signed_publisher(self):
        # The inherited source-only instructions bypassed the signed workflow.
        name = 'AGENTS.md'
        releases = read(name).split('## Releases\n', 1)[1]
        targets = {
            ((ROOT / name).parent / link.split('#', 1)[0]).resolve()
            for link in re.findall(r'\]\(([^)]+)\)', releases)
            if not link.startswith(('https://', 'http://'))
        }
        for owner in ('docs/updates.md', '.github/workflows/release-publish.yml'):
            self.assertIn((ROOT / owner).resolve(), targets)
        self.assertNotRegex(releases, r'\bgh\s+release\s+create\b')

    def test_agent_branch_guidance_matches_the_publisher_branch(self):
        workflow = read('.github/workflows/release-publish.yml')
        branches = set(re.findall(r"github\.ref == 'refs/heads/([^']+)'", workflow))
        self.assertEqual(len(branches), 1)
        branch = next(iter(branches))
        guidance = read('AGENTS.md').split('## Branches\n', 1)[1].split('\n## ', 1)[0]
        self.assertIn(f'`{branch}`', guidance)
        self.assertNotIn('`master`', guidance)

    def test_first_play_guides_and_optional_runtime_consent(self):
        self.assertIn('(docs/first-run.md)', read('README.md'))
        self.assertIn('(docs/first-run.ja.md)', read('README.ja.md'))
        self.assertIn('[日本語](first-run.ja.md)', read('docs/first-run.md'))
        self.assertIn('[English](first-run.md)', read('docs/first-run.ja.md'))
        for name in ('packaging/install.sh', 'packaging/install-release.sh'):
            installer = read(name)
            self.assertIn('[Y/n]', installer, name)
            self.assertIn(
                'case "$reply" in n|N|no|No|NO) alac=no;; *) alac=yes;; esac',
                installer, name,
            )
            self.assertIn('melbad', installer)
            self.assertIn('doctor', installer)

    def test_wrapper_docs_have_both_languages(self):
        self.assertIn('[日本語](wrapper.ja.md)', (ROOT / 'docs/wrapper.md').read_text())
        self.assertIn('[English](wrapper.md)', (ROOT / 'docs/wrapper.ja.md').read_text())

    def test_readme_screenshot_is_referenced_and_present(self):
        image = ROOT / 'docs/assets/melba-album.png'
        self.assertTrue(image.is_file())
        self.assertEqual(image.read_bytes()[:8], b'\x89PNG\r\n\x1a\n')
        self.assertIn('docs/assets/melba-album.png', read('README.md'))
        self.assertIn('docs/assets/melba-album.png', read('README.ja.md'))

    def test_internal_roadmap_is_not_the_front_door(self):
        self.assertNotIn('## Roadmap / TODO', read('README.md'))
        self.assertTrue((ROOT / 'docs/roadmap.md').is_file())


if __name__ == '__main__':
    unittest.main()
