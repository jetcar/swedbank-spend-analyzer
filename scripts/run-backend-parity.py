"""Run the same Python HTTP assertions against a locally launched backend."""
import argparse
import asyncio
import ipaddress
import json
import os
from pathlib import Path
import sys
import unittest
from urllib.parse import urlsplit, urlunsplit
from uuid import uuid4

import asyncpg


async def provision(url):
    parsed = urlsplit(url)
    try:
        loopback = ipaddress.ip_address(parsed.hostname or '').is_loopback
    except ValueError:
        loopback = parsed.hostname in {'localhost', 'host.docker.internal'}
    if not loopback or parsed.scheme != 'postgresql' or parsed.query or parsed.fragment:
        raise ValueError('Only a local PostgreSQL fixture server is allowed')
    name = 'bank_parity_' + uuid4().hex
    connection = await asyncpg.connect(url)
    try:
        # SQL identifiers cannot be bind parameters. This identifier is only a
        # fixed prefix plus uuid4().hex, never caller-controlled text.
        # nosemgrep: python.lang.security.audit.formatted-sql-query.formatted-sql-query, python.lang.security.audit.sqli.asyncpg-sqli.asyncpg-sqli, python.sqlalchemy.security.sqlalchemy-execute-raw-query.sqlalchemy-execute-raw-query
        await connection.execute(f'CREATE DATABASE "{name}"')
    finally:
        await connection.close()
    print(f'Synthetic database retained: {name}', flush=True)
    return urlunsplit(parsed._replace(path='/' + name))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--backend', choices=['python', 'rust'], required=True)
    parser.add_argument('--database-url', default=os.environ.get('TEST_DATABASE_URL'))
    parser.add_argument('--rust-binary', type=Path)
    parser.add_argument('--pattern', default='test_*.py')
    parser.add_argument('--report', type=Path, help='Write machine-readable test results')
    args = parser.parse_args()
    if not args.database_url:
        parser.error('--database-url or TEST_DATABASE_URL is required')
    if args.backend == 'rust' and (not args.rust_binary or not args.rust_binary.is_file()):
        parser.error('--rust-binary must identify a compiled local Rust backend')
    root = Path(__file__).resolve().parents[1]
    sys.path.insert(0, str(root / 'tests'))
    os.environ['PARITY_BACKEND'] = args.backend
    os.environ['PARITY_DATABASE_URL'] = asyncio.run(provision(args.database_url))
    if args.rust_binary:
        os.environ['PARITY_RUST_BINARY'] = str(args.rust_binary.resolve())
    suite = unittest.defaultTestLoader.discover(str(root / 'tests/parity'), pattern=args.pattern,
                                               top_level_dir=str(root / 'tests'))
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps({
            'backend': args.backend, 'tests': result.testsRun,
            'failures': [{'test': test.id(), 'traceback': trace} for test, trace in result.failures],
            'errors': [{'test': test.id(), 'traceback': trace} for test, trace in result.errors],
            'skipped': [{'test': test.id(), 'reason': reason} for test, reason in result.skipped],
        }, indent=2) + '\n', encoding='utf-8')
    return 0 if result.wasSuccessful() and result.testsRun and not result.skipped else 1


if __name__ == '__main__':
    sys.exit(main())
