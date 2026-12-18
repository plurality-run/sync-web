#!/usr/bin/env python3
"""Bounded signed route-viewpoint regression on four disposable loopback Ledgers."""
import json
import os
import socket
import subprocess
import sys
import time
from contextlib import ExitStack
from pathlib import Path
from four_node import Node, expect, root, stop

assert {name for _, name in socket.if_nameindex()} == {'lo'}
ports = range(21520, 21524)
a, b, c, d = urls = [f'http://127.0.0.1:{p}/interface' for p in ports]

def path(*urls):
    return '(' + ' '.join(map(json.dumps, urls)) + ')'

def datum(urls, steps=None):
    selectors = '' if steps is None else ' :steps (' + ' '.join(map(str, steps)) + ')'
    return '#sync(route ' + path(*urls) + selectors + ')'

def grant(node, incoming, rule):
    expect(node.evaluate('(call! :namespace context :resource authorization :method authorize! '
                         f':arguments ((principal {incoming}) (rule (quote {rule}))))'), '#t')

def alias(node, name, route):
    expect(node.evaluate('(call! :namespace context :resource aliases :method add! '
                         f':arguments ((principal {name}) (route {route})))'), '#t')

def step(node):
    return root(node, '(*step* "fixture-root")')

with ExitStack() as stack:
    ledger, run = Path(sys.argv[1]).resolve(), Path(sys.argv[2])
    run.mkdir()
    nodes, servers = [], []
    for i, (port, url) in enumerate(zip(ports, urls)):
        data = run / str(i)
        data.mkdir()
        log = stack.enter_context((data / 'server.log').open('xb'))
        proc = subprocess.Popen([str(ledger), '--port', str(port), '--database', str(data / 'db'),
                                 '--interface', url, '--secret', 'fixture-root', '--period', '0'], stdout=log,
                                stderr=log, env={**os.environ, 'SYNC_WEB_INTERFACE_SECRET': 'fixture-owner'})
        stack.callback(stop, proc)
        servers.append(proc)
        node = Node(port, 'fixture-owner')
        stack.callback(node.connection.close)
        nodes.append(node)
        for _ in range(80):
            assert proc.poll() is None, data
            try:
                node.connection.request('GET', '/')
                response = node.connection.getresponse()
                response.read()
                if response.status == 200:
                    break
            except ConnectionRefusedError:
                node.connection.close()
            time.sleep(.1)
        else:
            raise RuntimeError(f'{url} not ready')
    A, B, C, D = nodes
    klass = '''(define-class (routes)
      (define-method (write! self value) (set! (self '(1)) (expression->byte-vector value)) #f)
      (define-method (read self) (byte-vector->expression (self '(1))))
      (define-method (echo self value) value)
      (define-method (new-route self) (sync-datum '(route origin-6)))
      (define-method (terminal self) 'terminal-{name})
      (define-method (kind self value) (if (sync-datum? value) 'typed 'ordinary)))'''
    for node, name in zip(nodes, 'abcd'):
        expect(node.request('manage!', f'(operation (create :resource probe :class {klass.format(name=name)}))'), '#t')
    alias(A, 'origin-6', path(d))
    alias(B, 'origin-6', path(c))
    alias(B, 'from-a', path(a))
    grant(B, 'from-a', '(call! :resource probe :method new-route :arguments ())')
    for description_rule in (
        '(call! :resource probe)',
        '(recall :route () :steps (0))',
        '(recall :route () :steps (2))',
        '(recall :resource probe :route () :steps (0) :state 0)',
    ):
        grant(B, 'from-a', description_rule)
    grant(B, '(*public*)', '(call!)')
    nested_recall = f'(recall :resource probe :method read :route {path(c)} :steps (2 0) :state 1)'
    grant(B, 'from-a', nested_recall.replace(':route', ':arguments () :route'))
    expect(C.request('manage!', f'(operation (create :resource listed-only :class {klass.format(name="c")}))'), '#t')
    expect(C.request('manage!', f'(operation (create :namespace bridges :resource private-key-name '
                                  f':class {klass.format(name="c")}))'), '#t')
    expect(C.request('manage!', f'(operation (create :namespace custom :resource hidden-child '
                                  f':class {klass.format(name="c")}))'), '#t')
    alias(C, 'onward', path(d))
    val = '#sync(route onward :steps (-3 5))'
    expect(C.evaluate(f'(call! :resource probe :method write! :arguments ((value {val})))'), '#f')
    for principal, incoming in [('via-b', path(b, a)), ('from-b', path(b))]:
        alias(C, principal, incoming)
        for method in ['read', 'echo', 'kind', 'terminal']:
            grant(C, principal, f'(call! :resource probe :method {method} :arguments ...)')
        grant(C, principal, '(recall :resource probe :method read :arguments () :route () :steps (0) :state 1)')
        grant(C, principal, '(recall :route () :steps ((0 1)))')
        grant(C, principal, '(recall :resource probe :route () :steps (0) :state 0)')
    for i, j in [(0, 1), (1, 2), (0, 2)]:
        for x, y, role in [(i, j, 'initiate'), (j, i, 'accept')]:
            expect(nodes[x].request('configure!', f'(path (bridge {json.dumps(urls[y])})) (value {role})'), '#t')
    for n in range(4):
        if n == 1:
            expect(B.request('manage!', '(operation (delete :resource probe))'), '#t')
        if n == 2:
            expect(B.request('manage!', f'(operation (create :resource probe :class {klass.format(name="b")}))'), '#t')
        for node in nodes:
            expect(step(node), str(n))
        for i, j in [(0, 1), (1, 2), (0, 2)]:
            expect(nodes[i].request('configure!', f'(path (federation exchange {json.dumps(urls[j])})) (value #t)'), '#t')
    def digest(node):
        return root(node, '(*call* "fixture-root" (lambda (root) '
                          "(sync-digest ((root 'get) '(root object ledger)))))")

    producer_digest = digest(C)
    expect(D.evaluate('(call! :resource probe :method terminal)'), 'terminal-d')
    def routed(node, route, query, prefer=''):
        return node.request('evaluate!', f'(route {route}) (query {query}) {prefer}')
    before_description = digest(B)
    for query in ('(call!)', '(call! :resource probe)', '(recall :steps (0))',
                  '(recall :resource probe :steps (0) :state 0)'):
        expect(routed(A, path(b), query), B.evaluate(query))
    for query in ('(call! :resource probe :method read)', '(recall :steps (3))',
                  '(recall :resource probe :steps (2) :state 0)'):
        try:
            routed(A, path(b), query)
        except RuntimeError as error:
            assert 'authorization-error' in str(error), error
        else:
            raise AssertionError(f'Unexpected description grant for {query}')
    expect(digest(B), before_description)
    print('signed destination descriptions and exact operation and published-step grants passed', flush=True)
    read = '(call! :resource probe :method read)'
    returned = routed(A, path(b), '(call! :resource probe :method new-route)')
    expect(returned, datum((b, c)))
    terminal = '(call! :resource probe :method terminal)'
    explicit = routed(A, path(b, c), terminal)
    expect(explicit, 'terminal-c')
    expect(routed(A, returned, terminal), explicit)
    print('producer alias resolved at B; exact returned route reaches C under the explicit path grants', flush=True)
    expect(routed(B, path(c), read), datum((c, d), (-1, -3, 5)))
    expect(routed(A, path(b, c), read), datum((b, c, d), (-1, -1, -3, 5)))
    echo = '(call! :resource probe :method echo :arguments ((value #sync(route origin-6 :steps (-3 5)))))'
    expect(routed(A, path(b, c), echo), datum((b, c, b, a, d), (-1, -1, -1, -1, -3, 5)))
    expect(routed(A, path(b, c), '(call! :resource probe :method kind :arguments ((value (route onward))))'), 'ordinary')
    print('signed live arguments, results, exact paths, echo loop and lookalike passed', flush=True)
    alias(A, 'direct', path(c))
    # The known route is selected before the signed request. No direct incoming grant exists.
    try:
        routed(A, path(b, c), read, '(prefer-known-route? #t)')
    except RuntimeError as error:
        assert 'authorization-error' in str(error), error
    else:
        raise AssertionError('preferred route should use actual direct route grants, with no retry')
    expect(routed(A, path(b, c), read), datum((b, c, d), (-1, -1, -3, 5)))
    print('origin preference and actual route grant passed', flush=True)
    returned = A.evaluate(f'(call! :resource probe :method echo :arguments ((value {datum((b, c), (3, 2))})))')
    expect(returned, datum((b, c), (3, 2)))
    for target in (returned, datum((b, c), ()), datum((b, c), (-1, -1, -1))):
        for prefer in ('', '(prefer-known-route? #f)', '(prefer-known-route? #t)'):
            try:
                routed(A, target, read, prefer)
            except RuntimeError as error:
                assert 'requires an unstepped live destination' in str(error), error
            else:
                raise AssertionError('explicit destination steps not rejected')
    print('stepped values round-trip; all explicit destination steps rejected', flush=True)
    recall = f'(recall :resource probe :method read :route {path(b, c)} :steps (3 2 0) :state 1'
    expected_multihop = datum((b, c, d), (3, 2, -3, 5))
    expect(B.evaluate(nested_recall), datum((c, d), (2, -3, 5)))
    expect(routed(A, path(b), nested_recall), datum((b, c, d), (-1, 2, -3, 5)))
    expect(digest(C), producer_digest)
    print('live query containing historical recall rebases the result once', flush=True)
    descriptions = []
    for route, steps, terminal_query, node in (
        (path(b), '3 0', '(recall :steps (0))', B),
        (path(b), '3 2', '(recall :steps (2))', B),
        (path(b, c), '3 2 0', '(recall :steps (0))', C),
        (path(b, c), '3 2 1', '(recall :steps (1))', C),
        (path(b, c), '3 2 0', '(recall :resource probe :steps (0) :state 0)', C),
    ):
        selection = ' :resource probe :state 0' if ':resource' in terminal_query else ''
        query = f'(recall{selection} :route {route} :steps ({steps})'
        expected = node.evaluate(terminal_query)
        assert 'private-key-name' not in expected and 'hidden-child' not in expected, expected
        if node is C and not selection:
            assert '(custom ())' in expected, expected
        if node is B and steps == '3 0':
            assert '(bridges ' not in expected, expected
        expect(A.evaluate(query + ')'), expected)
        expect(A.evaluate(query + ' :save? #t)'), expected)
        descriptions.append((query, expected))
    try:
        A.evaluate(f'(recall :route {path(b)} :steps (3 1))')
    except RuntimeError as error:
        assert 'Terminal did not supply recall evidence' in str(error), error
    else:
        raise AssertionError('Description grant accepted a different step')
    grant(B, 'from-a', '(recall :route () :steps (1))')
    missing_content = f'(recall :route {path(b)} :steps (3 1)'
    expected = B.evaluate('(recall :steps (1))')
    assert '(content ' not in expected, expected
    expect(A.evaluate(missing_content + ' :save? #t)'), expected)
    descriptions.append((missing_content, expected))
    expect(A.evaluate(recall + ')'), expected_multihop)
    expect(A.evaluate(recall + ' :save? #t)'), expected_multihop)
    direct = f'(recall :resource probe :method read :route {path(c)} :steps (3 0) :state 1'
    saved = B.evaluate(direct + ' :save? #t)')
    expect(saved, datum((c, d), (3, -3, 5)))
    expect(digest(C), producer_digest)
    stop(servers[2])
    servers[2].wait()
    expect(B.evaluate(direct + ')'), saved)
    stop(servers[1])
    servers[1].wait()
    expect(A.evaluate(recall + ')'), expected_multihop)
    for query, expected in descriptions:
        expect(A.evaluate(query + ')'), expected)
    print('signed method and complete descriptions, absent/mixed namespaces and save/offline passed', flush=True)
