# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Run the release acceptance scenario on the assembled Linux assets."""

import argparse
import json
import os
import platform
from queue import Queue
from pathlib import Path
import shutil
import subprocess
import tempfile
from threading import Thread
from time import monotonic

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
PROJECTS = ('maven', 'gradle')
SCRIPT = "[c.declaration.target for c in workspace.find('example.answer').items[0].callers().items]"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def milestone(tag, pages):
    matches = [item for page in pages for item in page if item['title'] == tag]
    require(len(matches) == 1, f'Expected one milestone named {tag}, found {len(matches)}')
    require(matches[0]['open_issues'] == 0, f'Milestone {tag} has open issues')


def check_project(binary, project, env):
    for args in (['trust', '--grant', str(project)], ['sync', '--capture', 'off', '--project-dir', str(project)]):
        subprocess.run([binary, *args], cwd=project, env=env, check=True, timeout=300)
    require((project / '.vlie/project.json').is_file(), 'Sync did not produce the project model')
    result = subprocess.run([binary, 'check', '--no-sync', '--format', 'json', str(project)],
                            cwd=project, env=env, capture_output=True, text=True, timeout=180)
    require(result.returncode == 1, f'Expected diagnostic exit 1: {result.stderr}\n{result.stdout}')
    diagnostics = [json.loads(line) for line in result.stdout.splitlines()]
    require(len(diagnostics) == 1, f'Expected exactly one diagnostic: {diagnostics}')
    diagnostic = diagnostics[0]
    require(diagnostic['code'] == 'J08001' and diagnostic['severity'] == 'error'
            and diagnostic['file'].endswith('src/main/java/example/App.java')
            and diagnostic['range']['start']['line'] == 9, str(diagnostic))


def check_mcp(binary, project, env):
    requests = [
        ('server/discover', {}), ('tools/list', {}),
        ('tools/call', {'name': 'vlie_eval', 'arguments': {'script': SCRIPT, 'no_sync': True}}),
    ]
    frames = []
    for request_id, (method, params) in enumerate(requests, 1):
        params['_meta'] = {'io.modelcontextprotocol/protocolVersion': '2026-07-28',
                           'io.modelcontextprotocol/clientCapabilities': {'roots': {}}}
        frames.append(json.dumps({'jsonrpc': '2.0', 'id': request_id, 'method': method, 'params': params}))
    with subprocess.Popen([binary, 'mcp'], cwd=project, env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True) as process:
        messages = Queue()

        def read():
            for line in process.stdout:
                messages.put(line)
            messages.put(None)

        reader = Thread(target=read, daemon=True)
        reader.start()
        replies = {}
        deadline = monotonic() + 180
        try:
            for request_id, frame in enumerate(frames, 1):
                process.stdin.write(frame + '\n')
                process.stdin.flush()
                while request_id not in replies:
                    line = messages.get(timeout=max(0, deadline - monotonic()))
                    require(line is not None, 'MCP closed stdout before replying')
                    reply = json.loads(line)
                    require(reply.get('jsonrpc') == '2.0', f'Invalid MCP frame: {reply}')
                    if 'id' in reply:
                        require('result' in reply and reply['id'] == request_id, f'MCP failed: {reply}')
                        replies[request_id] = reply['result']
            process.stdin.close()
            require(process.wait(timeout=10) == 0, 'MCP exited unsuccessfully')
            require(messages.get(timeout=10) is None, 'Unexpected MCP output after final response')
        finally:
            if process.poll() is None:
                process.kill()
            process.wait()
            reader.join(timeout=10)
    require([tool['name'] for tool in replies[2]['tools']] == ['vlie_eval'], str(replies[2]))
    answer = replies[3]
    require(answer['isError'] is False, str(answer))
    require(json.loads(answer['content'][0]['text']) == ['example.App#caller'], str(answer))


def build_xtask():
    """Build `cargo xtask` under the runner's own Rust homes and return its path.

    `run` isolates HOME, which hides the installed toolchain and the Cargo
    cache from any later `cargo`, so the editor tests run the built binary.
    """
    messages = subprocess.check_output(
        ['cargo', 'build', '--locked', '-p', 'vlie-xtask', '--message-format=json-render-diagnostics'],
        cwd=ROOT, text=True)
    for line in reversed(messages.splitlines()):
        message = json.loads(line)
        if (message.get('reason') == 'compiler-artifact' and message['target']['name'] == 'xtask'
                and 'bin' in message['target']['kind'] and message.get('executable')):
            return Path(message['executable'])
    raise RuntimeError('cargo did not report the xtask executable')


def run(assets, version):
    xtask = build_xtask()
    with tempfile.TemporaryDirectory(prefix='vlie-acceptance-') as scratch:
        scratch = Path(scratch)
        home = scratch / 'home'
        home.mkdir()
        env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home / '.config'),
                   XDG_CACHE_HOME=str(home / '.cache'), XDG_DATA_HOME=str(home / '.local/share'),
                   GRADLE_USER_HOME=str(home / '.gradle'), VLIE_E2E_FIXTURES=str(HERE))
        # Maven's Java user.home can differ from HOME. Use one explicit
        # repository for the warm-up, CLI and both editors.
        env['MAVEN_ARGS'] = f'-Dmaven.repo.local={home / ".m2/repository"}'
        bin_dir = home / '.local/bin'
        env['PATH'] = str(bin_dir) + os.pathsep + env['PATH']
        env['VLIE_E2E_BINARY'] = str(bin_dir / 'vlie')
        subprocess.run(['sh', assets / 'install.sh', '--assets', assets, '--version', version], env=env, check=True)
        binary = bin_dir / 'vlie'
        require(subprocess.check_output([binary, 'version'], env=env, text=True).strip() == f'vlie {version}',
                'Installed version does not match the candidate')
        subprocess.run([xtask, 'editor-test', 'prepare-e2e',
                        '--model-project', HERE / 'maven'], cwd=ROOT, env=env, check=True)
        env['MAVEN_ARGS'] += ' -o'
        for name in PROJECTS:
            project = scratch / name
            shutil.copytree(HERE / name, project)
            check_project(binary, project, env)
            check_mcp(binary, project, env)
        editor_env = dict(env, PATH=os.environ['PATH'])
        require(shutil.which('vlie', path=editor_env['PATH']) is None,
                'VS Code acceptance requires an isolated PATH without a fallback Vlie')
        arch = {'x86_64': 'x64', 'aarch64': 'arm64'}[platform.machine()]
        subprocess.run(['xvfb-run', '-a', 'node', 'scripts/e2e.ts',
                        assets / f'vlie-{version}-linux-{arch}.vsix'], cwd=ROOT / 'editors/vscode',
                       env=editor_env, check=True)
        subprocess.run([xtask, 'editor-test', 'neovim-e2e'], cwd=ROOT, env=env, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('assets', type=Path)
    parser.add_argument('version')
    parser.add_argument('--milestones', type=Path)
    args = parser.parse_args()
    if args.milestones is not None:
        milestone('v' + args.version, json.loads(args.milestones.read_text()))
    run(args.assets.resolve(), args.version)


if __name__ == '__main__':
    main()
