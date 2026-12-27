"""Run the local gates, and print one line per gate.

usage: python3 -I tools/gates.py [GATE ...] [--first] [--log DIR] [--list]

The gates are a change's local proof, in this order: fmt, one package at a
time, because `cargo fmt --all` hands rustfmt every target of the workspace on
one command line, which passes Windows's limit (os error 206); clippy; the
workspace's tests; the determinism and shaping fingerprints, with the lines
that say they ran, the determinism ones again with `hyphenation`, whose page
needs the dictionaries; the font crate, the object crate and the facade without
default features, but for the doc tests of the last two, since an example in a
comment is of the default build; the clippy of the facade, and of the object
crate, with none of the parts that a build may leave out, over all the tests,
and with each part by itself, over the test files whose head names it; the
facade with `bundled-fonts`, and its clippy; the fallback faces' tests, the
font crate's and `fallback_tables` with `fallback-fonts` and the facade's whole
set with `fallback-fonts` and with `bundled-fonts,fallback-fonts`, and their
clippy in each; the eight examples, each with the line it must print; and
`xtask check`. CI runs the test gates alone, on pull requests
(`.github/workflows/ci.yml`). Name gates to run only those.

Each gate's whole output goes to `target/gates/<gate>.log`. The screen gets
one line per gate, ok or FAIL with its time and, for tests, the counts; a
failed gate adds its exit status, its failing tests and where each panicked
(or, for a should-panic test, returned), its first compiler errors with their
places, the files fmt would change, and the lines it had to print and did
not. Open a log only for what those lines do not say. Every gate runs, so one
run reports every failure; `--first` stops at the first. Exits 1 when a gate
fails, 2 for a gate that does not exist. It runs cargo and nothing else, and
changes nothing but its logs and cargo's own target directory.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..'))
FACADE = os.path.join(REPO, 'crates', 'tinker-pdf')
OBJECTS = os.path.join(REPO, 'crates', 'tinker-pdf-cos')
SHOWN = 10  # failing tests, errors or files a failed gate lists

TEST_RESULT = re.compile(r'^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored', re.M)
# A test's name, which a doc-test's spaces are part of, without the mode
# libtest prints after it (`- should panic`, `- compile fail`, `- compile`).
FAILED_TEST = re.compile(r'^test (.+?)(?: - (?:should panic|compile fail|compile))? \.\.\. FAILED$', re.M)
# `thread 'name' (id) panicked at place:`, and the same without the id.
PANICKED = re.compile(r"^thread '([^']+)'(?: \([^)]*\))? panicked at (\S+?):?$", re.M)
# A failing test's captured output, which holds its panic, under its name.
SECTION = re.compile(r'^---- (.+?) stdout ----$', re.M)
# A should-panic test that returned, as its captured output notes it.
NO_PANIC = re.compile(r'^note: test did not panic as expected(?: at (\S+))?$', re.M)
# Where one test binary's run, or one crate's doc-tests, begins.
RUN = re.compile(r'^\s+(?:Running|Doc-tests) ', re.M)
ERROR = re.compile(r'^(error(?:\[E\d+\])?: .+)$', re.M)
LOCATION = re.compile(r'^\s*--> (\S+)$', re.M)
FMT_DIFF = re.compile(r'^Diff in (\S+?)(?::(\d+):| at line (\d+):)$', re.M)

EXAMPLES = [('open', 'pages     3'), ('render', 'rendered  '), ('extract', 'Tinker fixture'),
            ('edit', 'the original, untouched'), ('create', 'read back page 1 says'),
            ('convert', 'as a document'), ('parallel', 'byte-identical to the serial render'),
            ('small_text', 'small text: 36 PNGs')]
# A command naming this runs once for each member of the workspace, in its place.
EACH_PACKAGE = '<each workspace package>'


def parts():
    """The facade's parts that a build may leave out, each a feature that `full` turns on."""
    with open(os.path.join(FACADE, 'Cargo.toml'), encoding='utf-8') as f:
        full = re.search(r'^full = \[(.*?)\]', f.read(), re.M | re.S)
    return re.findall(r'"([^"]+)"', full.group(1))


def suites(crate, part):
    """The arguments that name a crate's test files whose head, `#![cfg(...)]`, names a part."""
    head = re.compile(r'^#!\[cfg\([^\]]*"' + re.escape(part) + '"', re.M)
    out = []
    for name in sorted(os.listdir(os.path.join(crate, 'tests'))):
        path = os.path.join(crate, 'tests', name)
        if name.endswith('.rs') and os.path.isfile(path):
            with open(path, encoding='utf-8') as f:
                if head.search(f.read()):
                    out += ['--test', name[:-len('.rs')]]
    return out


# (name, [(command, lines it must print, whether it must print anything)])
GATES = [
    ('fmt', [(['cargo', 'fmt', '-p', EACH_PACKAGE, '--', '--check'], [], False)]),
    ('clippy', [(['cargo', 'clippy', '--workspace', '--all-targets', '--', '-D', 'warnings'], [], False)]),
    ('test', [(['cargo', 'test', '--workspace'], [], False)]),
    ('determinism', [(['cargo', 'test', '-p', 'tinker-pdf', '--test', 'determinism'],
                      [r'test result: ok\. [1-9][0-9]* passed', r'rendering_is_stable_across_targets [.]{3} ok'], False),
                     (['cargo', 'test', '-p', 'tinker-pdf', '--features', 'hyphenation', '--test', 'determinism'],
                      [r'test result: ok\. [1-9][0-9]* passed', r'rendering_is_stable_across_targets [.]{3} ok'], False)]),
    ('shaping', [(['cargo', 'test', '-p', 'tinker-pdf-shape', '--test', 'fingerprints'],
                  [r'test result: ok\. [1-9][0-9]* passed', r'shaping_is_stable_across_targets [.]{3} ok',
                   r'bidi_is_stable_across_targets [.]{3} ok'], False)]),
    ('font-no-default', [(['cargo', 'test', '-p', 'tinker-pdf-font', '--no-default-features'], [], False)]),
    ('cos-no-default', [(['cargo', 'test', '-p', 'tinker-pdf-cos', '--no-default-features',
                          '--lib', '--tests'], [], False)]),
    ('facade-no-default', [(['cargo', 'test', '-p', 'tinker-pdf', '--no-default-features',
                             '--lib', '--bins', '--tests', '--examples'], [], False)]),
    # Compiled and not run: a part's tests run in the default build, and a build with that part
    # alone is held to compiling, with the tests that are the part's own, without a warning. The
    # benches measure the whole engine and are built of no less.
    ('facade-parts', [(['cargo', 'clippy', '-p', 'tinker-pdf', '--no-default-features',
                        '--lib', '--tests', '--examples', '--', '-D', 'warnings'], [], False)]
                     + [(['cargo', 'clippy', '-p', 'tinker-pdf', '--no-default-features', '--features', part,
                          '--lib', *suites(FACADE, part), '--', '-D', 'warnings'], [], False)
                        for part in parts()]
                     # The two of them that are the object crate's.
                     + [(['cargo', 'clippy', '-p', 'tinker-pdf-cos', '--no-default-features',
                          '--lib', '--tests', '--', '-D', 'warnings'], [], False)]
                     + [(['cargo', 'clippy', '-p', 'tinker-pdf-cos', '--no-default-features', '--features', part,
                          '--lib', *suites(OBJECTS, part), '--', '-D', 'warnings'], [], False)
                        for part in ['scripts', 'signing']]),
    ('bundled-fonts', [(['cargo', 'test', '-p', 'tinker-pdf', '--features', 'bundled-fonts'], [], False)]),
    ('clippy-bundled-fonts', [(['cargo', 'clippy', '-p', 'tinker-pdf', '--features', 'bundled-fonts', '--all-targets',
                                '--', '-D', 'warnings'], [], False)]),
    ('fallback-fonts', [(['cargo', 'test', '-p', 'tinker-pdf-font', '--lib', '--features', 'fallback-fonts'], [], False),
                        (['cargo', 'test', '-p', 'tinker-pdf', '--features', 'fallback-fonts', '--test', 'fallback_tables'],
                         [], False),
                        (['cargo', 'test', '-p', 'tinker-pdf', '--features', 'fallback-fonts'], [], False),
                        (['cargo', 'test', '-p', 'tinker-pdf', '--features', 'bundled-fonts,fallback-fonts'], [], False)]),
    ('clippy-fallback-fonts', [(['cargo', 'clippy', '-p', 'tinker-pdf-font', '--features', 'fallback-fonts',
                                 '--all-targets', '--', '-D', 'warnings'], [], False),
                                (['cargo', 'clippy', '-p', 'tinker-pdf', '--features', 'fallback-fonts', '--all-targets',
                                  '--', '-D', 'warnings'], [], False),
                                (['cargo', 'clippy', '-p', 'tinker-pdf', '--features', 'bundled-fonts,fallback-fonts',
                                  '--all-targets', '--', '-D', 'warnings'], [], False)]),
    ('examples', [(['cargo', 'run', '-p', 'tinker-pdf', '--example', name], [re.escape(line)], True)
                  for name, line in EXAMPLES]),
    ('xtask', [(['cargo', 'run', '-p', 'xtask', '--', 'check'], [], False)]),
]


def counts(text):
    """passed, failed and ignored over every `test result:` line, or None when there is none."""
    found = TEST_RESULT.findall(text)
    if not found:
        return None
    return tuple(sum(int(x[i]) for x in found) for i in range(3))


def failures(text):
    """Each failing test, and how and where its output says it failed, or None.

    A test's place is the first panic in its captured output, whichever thread
    panicked: its own, `main` in a doc-test, or one it spawned; or, for a
    should-panic test that returned, the place libtest notes. A test that
    printed nothing falls back to a panic on a thread of its name. Each test
    binary's run is read alone, so two binaries' tests of one name keep their
    own places."""
    out = []
    starts = [0] + [m.start() for m in RUN.finditer(text)]
    for begin, end in zip(starts, starts[1:] + [len(text)]):
        run = text[begin:end]
        places = {}
        for name, place in PANICKED.findall(run):
            places.setdefault(name, f'panicked at {place}')
        sections = list(SECTION.finditer(run))
        for at, section in enumerate(sections):
            stop = sections[at + 1].start() if at + 1 < len(sections) else len(run)
            panic = PANICKED.search(run, section.end(), stop)
            returned = NO_PANIC.search(run, section.end(), stop)
            if panic:
                places[section.group(1)] = f'panicked at {panic.group(2)}'
            elif returned:
                places[section.group(1)] = 'did not panic as expected' + (
                    f' at {returned.group(1)}' if returned.group(1) else '')
        out.extend((name, places.get(name)) for name in FAILED_TEST.findall(run))
    return out


def details(text, repo):
    """What a failed gate's log says went wrong, a line each."""
    out = []
    for name, how in failures(text)[:SHOWN]:
        out.append(f'failed: {name}' + (f' ({how})' if how else ''))
    for m in list(ERROR.finditer(text))[:SHOWN]:
        loc = LOCATION.search(text, m.end(), m.end() + 400)
        follows = loc and not ERROR.search(text, m.end(), loc.start())
        out.append(m.group(1) + (f' ({loc.group(1)})' if follows else ''))
    for m in list(FMT_DIFF.finditer(text))[:SHOWN]:
        out.append(f'fmt would change {shown(m.group(1), repo)} at line {m.group(2) or m.group(3)}')
    return out


def shown(path, repo):
    """`path` relative to the repository where it is inside it. rustfmt on
    Windows names files by their extended-length form, `\\\\?\\C:\\...`, which
    `os.path.relpath` refuses to relate to `C:\\...` as another mount."""
    if path.startswith('\\\\?\\'):
        path = path[4:]
    if not os.path.isabs(path):
        return path
    try:
        return os.path.relpath(path, repo)
    except ValueError:
        return path


def resolve(argv):
    """The command as it can run here, and the environment it runs in: cargo
    from `CARGO_HOME` (`~/.cargo` by default) when PATH lacks it, as a shell
    that never read rustup's profile line does, with that folder put on PATH."""
    if argv[0] != 'cargo' or shutil.which('cargo'):
        return argv, None
    home = os.environ.get('CARGO_HOME') or os.path.join(os.path.expanduser('~'), '.cargo')
    found = shutil.which('cargo', path=os.path.join(home, 'bin'))
    if not found:
        return argv, None
    return [found] + argv[1:], dict(os.environ, PATH=os.path.join(home, 'bin') + os.pathsep + os.environ.get('PATH', ''))


def execute(argv, log, cwd):
    """Run one command, its output appended to the log; its exit status."""
    log.write(f'$ {" ".join(argv)}\n')
    log.flush()
    argv, env = resolve(argv)
    try:
        return subprocess.run(argv, cwd=cwd, stdout=log, stderr=subprocess.STDOUT, env=env).returncode
    except OSError as exc:
        log.write(f'cannot run {argv[0]}: {exc}\n')
        return 127


def members(log, cwd):
    """The workspace's members by name, sorted, as `cargo metadata` lists them,
    and None; or no names and why, which the log holds too."""
    argv = ['cargo', 'metadata', '--no-deps', '--format-version', '1']
    log.write(f'$ {" ".join(argv)}\n')
    log.flush()
    shown_argv = f'`{" ".join(argv[1:])}`'
    argv, env = resolve(argv)
    try:
        done = subprocess.run(argv, cwd=cwd, capture_output=True, env=env)
    except OSError as exc:
        log.write(f'cannot run {argv[0]}: {exc}\n')
        return [], f'cannot run {argv[0]}: {exc}'
    log.write(done.stderr.decode('utf-8', 'replace'))
    if done.returncode != 0:
        return [], f'{shown_argv} exited {done.returncode}'
    try:
        names = sorted(package['name'] for package in json.loads(done.stdout)['packages'])
    except (ValueError, KeyError, TypeError) as exc:
        log.write(f'its output is not the metadata: {exc}\n')
        return [], f'{shown_argv} printed no metadata'
    log.write(f'{len(names)} packages: {", ".join(names)}\n')
    return names, (None if names else f'{shown_argv} named no package')


def expand(steps, log, cwd, problems):
    """The steps as they run: one naming EACH_PACKAGE becomes one step a
    workspace member, the members read once for the gate."""
    out, names = [], None
    for argv, required, prints in steps:
        if EACH_PACKAGE not in argv:
            out.append((argv, required, prints))
            continue
        if names is None:
            names, why = members(log, cwd)
            if why:
                problems.append(f'{why}, so no package was checked')
        out.extend(([name if arg == EACH_PACKAGE else arg for arg in argv], required, prints)
                   for name in names)
    return out


def run_gate(name, steps, repo, logdir):
    path = os.path.join(logdir, f'{name}.log')
    start = time.monotonic()
    problems = []
    with open(path, 'w', encoding='utf-8') as log:
        for argv, required, prints in expand(steps, log, repo, problems):
            mark = log.tell()
            code = execute(argv, log, repo)
            log.flush()
            with open(path, encoding='utf-8', errors='replace') as f:
                f.seek(mark)
                text = f.read().split('\n', 1)[-1]
            if code == 127 and text.startswith('cannot run '):
                problems.append(text.split('\n', 1)[0])
            elif code != 0:
                problems.append(f'`{" ".join(argv[1:])}` exited {code}')
            if prints and not text.strip():
                problems.append(f'`{" ".join(argv[1:])}` printed nothing')
            for pattern in required:
                if not re.search(pattern, text, re.M):
                    problems.append(f'`{" ".join(argv[1:])}` did not print /{pattern}/')
    with open(path, encoding='utf-8', errors='replace') as f:
        text = f.read()
    return problems, text, time.monotonic() - start, path


def main(argv):
    ap = argparse.ArgumentParser(description="Run the checks CI's test job runs, one line per gate.")
    ap.add_argument('gates', nargs='*', help='the gates to run (default: all)')
    ap.add_argument('--first', action='store_true', help='stop at the first gate that fails')
    ap.add_argument('--log', default=os.path.join(REPO, 'target', 'gates'), help='where the logs go')
    ap.add_argument('--list', action='store_true', help='print each gate and its commands, and run none')
    ap.add_argument('--repo', default=REPO, help=argparse.SUPPRESS)
    args = ap.parse_args(argv)
    names = [g for g, _ in GATES]
    unknown = [g for g in args.gates if g not in names]
    if unknown:
        print(f'no gate called {", ".join(unknown)}; the gates are {", ".join(names)}')
        return 2
    chosen = [(g, steps) for g, steps in GATES if not args.gates or g in args.gates]
    if args.list:
        for g, steps in chosen:
            print(f'{g}: ' + '; '.join(' '.join(a) for a, _, _ in steps))
        return 0
    os.makedirs(args.log, exist_ok=True)
    # Under -I Python reads neither PYTHONUTF8 nor PYTHONIOENCODING, and a
    # console's code page cannot print every character a log may hold: one
    # it cannot is replaced, where raising would stop every later gate.
    if hasattr(sys.stdout, 'reconfigure'):
        sys.stdout.reconfigure(errors='replace')
    failed, ran = [], 0
    for g, steps in chosen:
        ran += 1
        problems, text, secs, path = run_gate(g, steps, args.repo, args.log)
        c = counts(text)
        tally = f'  {c[0]} passed, {c[1]} failed, {c[2]} ignored' if c else ''
        print(f'{"FAIL" if problems else "ok  "}  {g:<21} {secs:7.1f}s{tally}', flush=True)
        if problems:
            failed.append(g)
            for line in problems + details(text, args.repo):
                print(f'      {line}')
            print(f'      log: {shown(path, args.repo)}')
            if args.first:
                break
    print(f'{ran} gates: {ran - len(failed)} ok' + (f', {len(failed)} failed ({", ".join(failed)})' if failed else ''))
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
