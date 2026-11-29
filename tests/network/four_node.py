#!/usr/bin/env python3
"""Four disposable loopback Ledgers: mixed push and pull transfers."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
import http.client
import json
import math
import os
from pathlib import Path
import random
import socket
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "load"))
from single_node import Node, call, expect  # noqa: E402

PORTS = range(21520, 21524)
URLS = [f"http://127.0.0.1:{port}/interface" for port in PORTS]
KEYS = 8
ADJACENT = [((i - 1) % 4, (i + 1) % 4) for i in range(4)]


def paths(source, hops):
    walks = [(source,)]
    for _ in range(hops):
        walks = [walk + (peer,) for walk in walks for peer in ADJACENT[walk[-1]]]
    return [walk for walk in walks if walk[-1] != source]


def routes(walk):
    return "(" + " ".join(json.dumps(URLS[i]) for i in walk) + ")"


def root(node, body):
    conn = node.connection
    conn.request("POST", "/interface", body.encode(), {"Content-Type": "application/scheme"})
    response = conn.getresponse()
    text = response.read().decode().strip()
    if response.status != 200 or text.startswith("(error "):
        raise RuntimeError(text[:250])
    return text


def setup(nodes, choices):
    for i, node in enumerate(nodes):
        node.create("values", "value-map.scm")
        for key in range(KEYS):
            expect(node.evaluate(call("write!", key, i * KEYS + key)), "#f")
        policy = [f"((federation 'configure!) {json.dumps(URLS[j])} '{'connect' if i < j else 'accept'})"
                  for j in ADJACENT[i]]
        bindings = sorted({tuple(reversed(walk[:-1])) for group in choices for walk in group if walk[-1] == i})
        grants = []
        for index, reverse in enumerate(bindings):
            name = f"origin-{index}"
            grants.append(f"((ledger 'call!) ctx (word 'routes) 'add! '({name} {routes(reverse)}))")
            grants.append(f"((ledger 'call!) ctx (word 'authorization) 'authorize! '({name} (call! :resource values :method write! :arguments ((tag expression) ...))))")
            for key in range(KEYS):
                grants.append(f"((ledger 'call!) ctx (word 'authorization) 'authorize! '({name} (call! :resource values :method read :arguments ((key key-{key})))))")
        expect(root(node, f'''(*call* "fixture-root" (lambda (root)
          (let* ((ledger (sync-eval ((root 'get) '(root object ledger))))
                 (federation (sync-eval ((root 'get) '(root object federation))))
                 (word expression->byte-vector) (ctx (word 'context)))
            {' '.join(policy + grants)}
            ((root 'set!) '(root object ledger) (ledger))
            ((root 'set!) '(root object federation) (federation)) #t)))'''), "#t")
        expect(root(node, '(*step* "fixture-root")'), "0")
    for step in range(1, 5):
        for i, node in enumerate(nodes):
            for j in ADJACENT[i]:
                if step > 1 or i < j:
                    expect(node.request("configure!", f"(path (federation exchange {json.dumps(URLS[j])})) (value #t)"), "#t")
        for node in nodes:
            expect(root(node, '(*step* "fixture-root")'), str(step))


def activity(nodes, i, walk, key, direction):
    node = nodes[i]

    def routed(query):
        return node.request("evaluate!", f"(route {routes(walk[1:])}) (query {query})")

    read, write = (node.evaluate, routed) if direction == "push" else (routed, node.evaluate)
    try:
        value = read(call("read", key))
        if not (value.startswith("(expression ") and value.endswith(")")):
            raise ValueError(f"bad read result: {value[:120]}")
        value = int(value[12:-1])
    except (OSError, http.client.HTTPException, RuntimeError, ValueError) as error:
        return "read_error", None, str(error)
    try:
        expect(write(call("write!", key, value)), "#f")
    except RuntimeError as error:
        status = "write_error" if str(error).startswith("request failed: HTTP 200: (error ") else "uncertain_write"
        return status, value, str(error)
    except (OSError, http.client.HTTPException, ValueError) as error:
        return "uncertain_write", value, str(error)
    return "success", value, None


def check_transfer(expected, request, result):
    i, walk, key, direction = request
    status, value, _ = result
    source, destination = (i, walk[-1]) if direction == "push" else (walk[-1], i)
    wanted = expected[source, key]
    if status == "success":
        expected[destination, key] = wanted
    if status != "read_error" and value != wanted:
        return dict(direction=direction, source=source, key=key, expected=wanted, actual=value)
    return None


def check_maps(nodes, expected):
    errors = []
    for (i, key), value in expected.items():
        try:
            expect(nodes[i].evaluate(call("read", key)), f"(expression {value})")
        except (OSError, http.client.HTTPException, RuntimeError, ValueError) as error:
            errors.append(dict(node=i, key=key, detail=str(error)))
    return errors


def run(nodes, choices, args):
    rng = [random.Random(args.seed + i) for i in range(4)]
    key_rng = random.Random(args.seed)
    direction_rng = [random.Random(f"direction:{args.seed}:{i}") for i in range(4)]
    expected = {(i, key): i * KEYS + key for i in range(4) for key in range(KEYS)}
    for direction, key in (("push", 0), ("pull", 1)):
        request = (0, (0, 1), key, direction)
        result = activity(nodes, *request)
        mismatch = check_transfer(expected, request, result)
        landing_errors = check_maps(nodes, expected)
        if result[0] != "success" or mismatch or landing_errors:
            raise RuntimeError(f"{direction} preflight: {result}; {mismatch}; {landing_errors}")
    counts = {direction: Counter() for direction in ("push", "pull")}
    hops, errors, observations = Counter(), [], []
    loop_walks = 0
    next_step = None
    publication_step = 5
    with ThreadPoolExecutor(max_workers=4) as pool:
        for round_index in range(args.rounds + 1):
            if round_index <= 1:
                started = time.monotonic()
            if round_index == 1:
                next_step = started + args.period
            if next_step is not None and time.monotonic() >= next_step:
                publications = [pool.submit(root, node, '(*step* "fixture-root")') for node in nodes]
                for publication in publications:
                    expect(publication.result(), str(publication_step))
                publication_step += 1
                next_step += args.period
            requests = []
            # Distinct keys make concurrent writes verifiable without assuming completion order.
            for i, key in enumerate(key_rng.sample(range(KEYS), 4)):
                direction = "push" if direction_rng[i].getrandbits(1) else "pull"
                requests.append((i, rng[i].choice(choices[i]), key, direction))
            futures = [pool.submit(activity, nodes, *request) for request in requests]
            for request, future in zip(requests, futures):
                _, walk, key, direction = request
                result = future.result()
                status, _, detail = result
                observations.append((round_index, request, result))
                if status != "success":
                    errors.append(dict(round=round_index, walk=walk, key=key,
                                       direction=direction, status=status, detail=detail))
                if round_index:
                    counts[direction][status] += 1
                    counts[direction]["attempts"] += 1
                    hops[len(walk) - 1] += 1
                    loop_walks += int(len(set(walk)) != len(walk))
            if errors:
                break
            if round_index != args.rounds:
                due = started + (round_index if round_index else 1) * args.activity
                time.sleep(max(0, due - time.monotonic()))
        elapsed = time.monotonic() - started
    read_mismatches = []
    for round_index, request, result in observations:
        mismatch = check_transfer(expected, request, result)
        if mismatch:
            read_mismatches.append(dict(round=round_index, **mismatch))
    verification_errors = check_maps(nodes, expected)
    directions = {direction: dict(attempts=c["attempts"], successes=c["success"],
                                  successful_reads=c["attempts"] - c["read_error"],
                                  read_errors=c["read_error"], write_errors=c["write_error"],
                                  uncertain_writes=c["uncertain_write"])
                  for direction, c in counts.items()}
    completed = sum(c["success"] for c in counts.values())
    report = dict(topology=ADJACENT, seed=args.seed, hop_counts=hops, period=args.period,
                  activity=args.activity, mode="paced" if args.activity else "unpaced",
                  publication_rounds=publication_step - 5, publication_schedule="round boundaries",
                  concurrency=4, warmup_rounds=1, rounds_requested=args.rounds,
                  rounds_measured=round_index, deterministic_landing_checks=2,
                  elapsed_seconds=elapsed, attempts=sum(hops.values()),
                  directions=directions, completed_transfers=completed, loop_walks=loop_walks,
                  transactions_per_second=completed / elapsed,
                  errors=errors, read_mismatches=read_mismatches,
                  verification_errors=verification_errors,
                  verified_keys=len(expected) - len(verification_errors))
    print(json.dumps(report, indent=2), flush=True)
    return bool(errors or read_mismatches or verification_errors)


def stop(proc):
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ledger", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--period", type=float, default=float(os.getenv("PERIOD", "8")))
    parser.add_argument("--activity", type=float, default=float(os.getenv("ACTIVITY", "8")))
    parser.add_argument("--rounds", type=int, default=4)
    parser.add_argument("--seed", type=int, default=19)
    args = parser.parse_args()
    if (not math.isfinite(args.period) or not math.isfinite(args.activity)
            or args.period <= 0 or args.activity < 0 or args.rounds < 1):
        parser.error("positive period/rounds and nonnegative activity required")
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        parser.error("run inside a disposable loopback-only network namespace")
    args.output.mkdir()
    choices = [sum((paths(i, n) for n in (1, 2, 3)), []) for i in range(4)]
    with ExitStack() as stack:
        nodes = []
        for i, (port, url) in enumerate(zip(PORTS, URLS)):
            data = args.output / str(i)
            data.mkdir()
            log = stack.enter_context((data / "server.log").open("xb"))
            proc = subprocess.Popen([str(args.ledger.resolve()), "--port", str(port), "--database",
                                     str(data / "db"), "--interface", url, "--secret", "fixture-root",
                                     "--period", "0"], stdout=log, stderr=log,
                                    env={**os.environ, "SYNC_WEB_INTERFACE_SECRET": "fixture-owner"})
            stack.callback(stop, proc)
            node = Node(port, "fixture-owner")
            stack.callback(node.connection.close)
            nodes.append(node)
            for _ in range(50):
                if proc.poll() is not None:
                    raise RuntimeError(f"Ledger {i} exited during startup")
                try:
                    node.connection.request("GET", "/")
                    response = node.connection.getresponse()
                    response.read()
                    if response.status == 200:
                        break
                except ConnectionRefusedError:
                    node.connection.close()
                time.sleep(.1)
            else:
                raise RuntimeError(f"Ledger {i} not ready")
        setup(nodes, choices)
        return run(nodes, choices, args)


if __name__ == "__main__":
    sys.exit(main())
