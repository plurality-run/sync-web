#!/usr/bin/env python3
"""Single-owner Ledger benchmark for a disposable, fresh node."""

import argparse
import http.client
import json
import os
from pathlib import Path
import re
import time


RECORDS = Path(__file__).resolve().parents[2] / "records" / "lisp"


def call(method, key, value=None):
    fields = f"(key key-{key})"
    if value is not None:
        fields += f" (tag expression) (value {value})"
    return f"(call! :resource values :method {method} :arguments ({fields}))"


def batch(calls):
    fields = " ".join(f"(item-{index} {item})" for index, item in enumerate(calls))
    return f"(call! :resource batch :method collect :arguments ({fields}))"


def result_list(values):
    return "(" + " ".join(values) + ")"


class Node:
    def __init__(self, port, credential):
        self.connection = http.client.HTTPConnection("127.0.0.1", port, timeout=25)
        self.authentication = f"(authentication ((credentials {json.dumps(credential)})))"

    def request(self, method, arguments):
        body = f"((function {method}) (arguments ({arguments})) {self.authentication})"
        self.connection.request("POST", "/interface", body.encode(),
                                {"Content-Type": "text/plain; charset=utf-8"})
        response = self.connection.getresponse()
        text = response.read().decode().strip()
        if response.status != 200 or text.startswith("(error "):
            raise RuntimeError(f"request failed: HTTP {response.status}: {text[:300]}")
        return text

    def create(self, resource, filename):
        source = (RECORDS / filename).read_text()
        expect(self.request("manage!", f"(operation (create :resource {resource} :class {source}))"), "#t")

    def evaluate(self, query):
        return self.request("evaluate!", f"(query {query})")


def expect(received, expected):
    if received != expected:
        raise ValueError(f"result mismatch: expected {expected[:160]!r}, got {received[:160]!r}")


def run(node, trials):
    node.create("values", "value-map.scm")
    node.create("batch", "batch-collector.scm")
    rows = []
    for size in (1, 10, 100, 1000):
        keys = range(size)
        collect = batch if size != 1 else lambda calls: calls[0]
        pack = result_list if size != 1 else lambda values: values[0]
        read = collect([call("read", key) for key in keys])
        for trial in range(trials + 1):
            values = [size * 1000000 + trial * size + key for key in keys]
            write = collect([call("write!", key, value) for key, value in zip(keys, values)])
            expect_write = pack(["#f"] * size)
            expect_read = pack([f"(expression {value})" for value in values])
            start = time.perf_counter_ns()
            actual_write = node.evaluate(write)
            write_ns = time.perf_counter_ns() - start
            expect(actual_write, expect_write)
            # An untimed independent request verifies the exact committed values.
            expect(node.evaluate(read), expect_read)
            start = time.perf_counter_ns()
            actual_read = node.evaluate(read)
            read_ns = time.perf_counter_ns() - start
            expect(actual_read, expect_read)
            if trial:
                for operation, elapsed_ns in (("write", write_ns), ("read", read_ns)):
                    rows.append(dict(size=size, trial=trial, operation=operation,
                                     elapsed_ns=elapsed_ns, items_per_second=size * 1e9 / elapsed_ns))
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--trials", type=int, default=5)
    args = parser.parse_args()
    credential = os.environ.get("SYNC_WEB_INTERFACE_SECRET", "")
    if not re.fullmatch(r"[A-Za-z0-9._-]+", credential) or args.trials < 1:
        parser.error("set a Scheme-safe SYNC_WEB_INTERFACE_SECRET and use at least one trial")
    node = Node(args.port, credential)
    try:
        print(json.dumps({"warmup_per_size": 1, "trials": args.trials,
                          "measurements": run(node, args.trials)}, indent=2))
    finally:
        node.connection.close()


if __name__ == "__main__":
    main()
