"""Synthetic release acceptance. Child environments have no language runtime on PATH."""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time


def smoke(binary):
    binary = str(Path(binary).resolve())
    fixture = json.loads((Path(__file__).resolve().parents[1] / 'fixtures/smoke.json').read_text())
    with tempfile.TemporaryDirectory(prefix='terrarium-smoke-') as td:
        base = Path(td)
        env = {'PATH': str(base / 'no-runtime'), 'HOME': str(base)}
        def run(*args):
            p = subprocess.run([binary, *map(str, args)], env=env, cwd=base,
                               capture_output=True, text=True, timeout=30)
            assert p.returncode == 0, p.stderr
            v = json.loads(p.stdout)
            assert v['ok'] is True and v['schemaVersion'] == 1
            return v['data']
        def verify(world):
            v = run('verify', '--world', world)
            assert v['storage']['ok'] is True and v['worldValidated'] is True
        assert run('version')['version'] == '0.1.0'
        a, b, c = base/'a', base/'b', base/'restored'
        run('init', '--world', a, '--seed', fixture['seed'], '--config', json.dumps(fixture['config']))
        first = run('run', '--world', a, '--ticks', 100, '--seconds', 5, '--cpu-percent', 25)
        assert first['changes']['tickDelta'] == 100
        population = run('inspect', '--world', a, '--kind', 'population', '--limit', 1)
        ids = [x['id'] for x in population['items']]
        if ids:
            run('watch', '--world', a, '--label', 'synthetic', '--ids', ids[0])
        before = (a/'head.json').read_bytes()
        for kind in ['lineages', 'cohorts', 'regions', 'telemetry']:
            run('inspect', '--world', a, '--kind', kind, '--limit', 10)
        run('status', '--world', a)
        run('diff', '--world', a)
        run('events', '--world', a, '--limit', 10)
        assert (a/'head.json').read_bytes() == before
        run('fork', '--world', a, '--to', b)
        for world, batches, mode in [(a, [20, 30], 'full'), (b, [50], 'none')]:
            for ticks in batches:
                run('run', '--world', world, '--ticks', ticks, '--seconds', 5, '--cpu-percent', 100, '--observe', mode)
            run('export', '--world', world, '--output', base/(world.name+'.json'))
            verify(world)
        assert json.loads((base/'a.json').read_text()) == json.loads((base/'b.json').read_text())
        run('init', '--world', c, '--import', base/'a.json')
        verify(c)
        # Disposable process loss after an actual periodic commit.
        child = subprocess.Popen([binary, 'run', '--world', str(c), '--seconds', '30',
                                  '--cpu-percent', '25', '--checkpoint-seconds', '0.05'],
                                 env=env, cwd=base, stdout=subprocess.DEVNULL,
                                 stderr=subprocess.PIPE)
        try:
            deadline = time.monotonic()+10
            while time.monotonic() < deadline:
                assert child.poll() is None, 'writer exited before SIGKILL'
                if json.loads((c/'head.json').read_text())['generation'] > 1:
                    break
                time.sleep(0.01)
            else:
                raise AssertionError('no periodic checkpoint observed')
            child.send_signal(signal.SIGKILL)
            assert child.wait(timeout=10) == -signal.SIGKILL
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
            child.stderr.close()
        # SIGKILL can interrupt a publication after writing a complete orphan.
        # Explicit recovery is authorized here only because this is a disposable fixture.
        run('recover', '--world', c)
        run('run', '--world', c, '--ticks', 1, '--seconds', 5, '--cpu-percent', 25)
        verify(c)
        # Damaged head is not silently reinitialized. Restore from intact generations.
        (c/'head.json').write_text('synthetic corrupt head')
        bad = subprocess.run([binary, 'status', '--world', str(c)], env=env, cwd=base,
                             capture_output=True, text=True, timeout=10)
        assert bad.returncode != 0 and json.loads(bad.stderr)['ok'] is False
        run('recover', '--world', c)
        verify(c)
        final = run('status', '--world', c)
        return {'runtimePathEmpty': True, 'finiteTickDelta': first['changes']['tickDelta'],
                'readOnlyHeadUnchanged': True, 'forkObservationResumeFullStateEqual': True,
                'sigkillPeriodicCommitObserved': True, 'explicitRecoveryValidated': True,
                'finalTick': final['summary']['tick'], 'generation': final['generation'],
                'candidateClaim': 'No biological discovery is asserted by this synthetic test.'}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary')
    args = parser.parse_args()
    print(json.dumps(smoke(args.binary), indent=2))
