"""Real nginx gateway using production routing and retained local artifacts.

Run the parity runner on the Docker host. Linux uses host networking with explicit
loopback listen addresses; Docker Desktop uses loopback-published ports and its
host.docker.internal forwarding. No remote Docker daemon is supported.
Build bank-parity-nginx:local with deploy/Dockerfile.nginx before running.
"""
import asyncio
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from uuid import uuid4

import httpx

from .support import ROOT, free_port


class NginxGateway:
    def __init__(self, app_port, mcp_port):
        self.name = 'bank-parity-gateway-' + uuid4().hex
        self.started = False
        self.app_port, self.mcp_port = free_port(), free_port()
        self.app_url = f'http://127.0.0.1:{self.app_port}'
        self.mcp_url = f'http://127.0.0.1:{self.mcp_port}'
        linux = sys.platform.startswith('linux')
        upstream = '127.0.0.1' if linux else 'host.docker.internal'
        config = (ROOT / 'deploy/nginx-gateway.conf').read_text(encoding='utf-8')
        config = config.replace('http://app:8000', f'http://{upstream}:{app_port}')
        config = config.replace('http://mcp:8001', f'http://{upstream}:{mcp_port}')
        config = config.replace('(8000|8001)', f'({self.app_port}|{self.mcp_port})')
        if linux:
            config = config.replace('listen 8000', f'listen 127.0.0.1:{self.app_port}')
            config = config.replace('listen 8001', f'listen 127.0.0.1:{self.mcp_port}')
        with tempfile.NamedTemporaryFile(prefix=self.name, suffix='.conf', delete=False) as file:
            file.write(config.encode())
            self.config_path = Path(file.name)
        self.arguments = ['docker', 'run', '-d', '--name', self.name]
        if linux:
            self.arguments += ['--network', 'host']
        else:
            self.arguments += ['-p', f'127.0.0.1:{self.app_port}:8000',
                               '-p', f'127.0.0.1:{self.mcp_port}:8001']
        self.arguments += ['--mount', f'type=bind,source={self.config_path},target=/etc/nginx/nginx.conf,readonly',
                           '--entrypoint', 'nginx', 'bank-parity-nginx:local', '-g', 'daemon off;']

    async def start(self):
        # Refuse explicit remote endpoints rather than starting containers elsewhere.
        if os.environ.get('DOCKER_HOST', '').startswith(('tcp:', 'ssh:')):
            raise RuntimeError('MCP parity requires a local Docker daemon')
        context = await asyncio.to_thread(subprocess.run,
            ['docker', 'context', 'inspect', '--format', '{{json .Endpoints.docker.Host}}'],
            capture_output=True, text=True, timeout=10)
        if context.returncode or not json.loads(context.stdout).startswith(('unix:', 'npipe:')):
            raise RuntimeError('MCP parity requires a local Docker context')
        result = await asyncio.to_thread(subprocess.run, self.arguments, capture_output=True, text=True, timeout=30)
        if result.returncode:
            raise AssertionError('Local nginx gateway did not start: ' + result.stderr)
        self.started = True
        async with httpx.AsyncClient(trust_env=False, timeout=2) as client:
            for _ in range(100):
                try:
                    response = await client.get(self.app_url + '/health')
                    if response.status_code == 200:
                        return
                except httpx.TransportError:
                    pass
                await asyncio.sleep(.1)
        logs = await asyncio.to_thread(subprocess.run, ['docker', 'logs', self.name],
                                       capture_output=True, text=True, timeout=10)
        raise AssertionError('Local gateway did not become ready: ' + logs.stdout + logs.stderr)

    async def close(self):
        # Stop only this uniquely named fixture; retain container/config for diagnosis.
        if not self.started:
            return
        await asyncio.to_thread(subprocess.run, ['docker', 'stop', '-t', '2', self.name],
                                capture_output=True, timeout=15)
