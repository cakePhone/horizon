import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


SCRIPT = Path(__file__).resolve().parents[1] / 'tools' / 'chunk_cache_summary.py'


class ChunkCacheSummaryTests(unittest.TestCase):
    def test_hit_rates_use_any_round_with_counters(self):
        missing = {
            'mspt': {'average': 1, 'p95': 2, 'p99': 3},
            'rss_mb': {'mean': 10, 'max': 20},
            'cpu_percent': 5,
            'chunks_per_second': 10,
        }
        counters = {
            'lookups': 4, 'hits': 3, 'inserts': 1, 'peak_bytes': 0,
            'bytes': 0, 'wasted': 0, 'saved_ms': 0,
        }
        measured = {
            **missing,
            'chunk_cache': {
                'sections': counters,
                'frames': counters,
                'heights': counters,
                'compress_ms': 0,
                'peak_queued_bytes': 0,
            },
        }
        with tempfile.TemporaryDirectory() as directory:
            report = Path(directory) / 'scenario.server.json'
            for runs, expected in (
                ([missing, measured], ['75.0'] * 3),
                ([measured, missing], ['75.0'] * 3),
                ([missing], ['None'] * 3),
            ):
                with self.subTest(runs=runs):
                    report.write_text(json.dumps({'runs': runs}), encoding='utf-8')
                    result = subprocess.run(
                        [sys.executable, str(SCRIPT), directory],
                        check=True, capture_output=True, text=True,
                    )
                    cache_columns = result.stdout.splitlines()[1].split('|', 1)[1].split()
                    self.assertEqual(cache_columns[:3], expected)
