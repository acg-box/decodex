"""Check the native auto-compaction policy on native sampling, prediction forks and the source thread."""

import json
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from async_compaction import configure_provider
from native_session import Session


def case(history_mode):
    requests = []
    source_compacted = threading.Event()

    class Provider(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            request = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            items = request['input']
            compacting = any(item['type'] == 'compaction_trigger' for item in items)
            context = json.dumps(items)
            scope = next((kind for marker, kind in [('Check the source threshold.', 'source'),
                        ('Suggest a response.', 'prediction'), ('Sample one reply.', 'sample')]
                         if marker in context), 'setup')
            requests.append((scope, compacting))
            identity = 'response-' + str(len(requests))
            output = ({'type': 'compaction', 'encrypted_content': 'SOURCE_CHECKPOINT'} if compacting
                      else {'type': 'message', 'role': 'assistant', 'id': identity,
                            'content': [{'type': 'output_text', 'text': 'Fixture reply.'}]})
            if scope == 'prediction' and not compacting and requests.count(('prediction', False)) == 1:
                output = {'type': 'function_call', 'namespace': 'collaboration', 'name': 'list_agents',
                          'call_id': 'read-agents', 'arguments': '{}'}
            tokens = 3000 if len(requests) == 1 or compacting else 70000
            frames = [
                {'type': 'response.created', 'response': {'id': identity}},
                {'type': 'response.output_item.done', 'item': output},
                {'type': 'response.completed', 'response': {'id': identity, 'usage': {
                    'input_tokens': tokens, 'output_tokens': 0, 'total_tokens': tokens}}},
            ]
            payload = ''.join(f'data: {json.dumps(frame)}\n\n' for frame in frames).encode()
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream')
            self.send_header('Content-Length', str(len(payload)))
            self.send_header('x-codex-turn-state', 'fixture-model-pin')
            self.end_headers()
            self.wfile.write(payload)
            if compacting and scope == 'source':
                source_compacted.set()

    with ThreadingHTTPServer(('127.0.0.1', 0), Provider) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            with tempfile.TemporaryDirectory(prefix='dx-prediction-policy-', dir='/tmp') as home:
                configure_provider(home, server.server_port)
                session = Session(home)
                try:
                    source = session.call('thread/start', {
                        'cwd': home, 'historyMode': history_mode, 'approvalPolicy': 'never',
                        'sandbox': 'read-only'})['thread']['id']

                    def turn(thread, prompt):
                        started = session.call('turn/start', {'threadId': thread,
                            'input': [{'type': 'text', 'text': prompt}]})
                        session.done()
                        return started['turn']['id']

                    first = turn(source, 'Establish the source history.')
                    sampled = session.call('thread/sample', {'threadId': source,
                        'expectedTurnId': first, 'prompt': 'Sample one reply.'})
                    assert sampled['text'] == 'Fixture reply.'
                    child = session.call('thread/fork', {'threadId': source, 'ephemeral': True,
                        'experimentalPredictionMode': True, 'excludeTurns': True})['thread']['id']
                    turn(child, 'Suggest a response.')
                    turn(child, 'Continue the prediction.')
                    turn(source, 'Check the source threshold.')
                    assert source_compacted.wait(10), 'Ordinary source must trigger background compaction.'
                    assert sorted(requests) == sorted([('setup', False), ('sample', False),
                        ('prediction', False), ('prediction', False), ('prediction', False),
                        ('source', False), ('source', True)]), (history_mode, requests)
                    return {'history_mode': history_mode, 'requests': len(requests),
                            'sample_compactions': 0, 'prediction_compactions': 0, 'source_compactions': 1}
                finally:
                    session.close()
        finally:
            server.shutdown()


def main():
    results = [case(mode) for mode in ('legacy', 'paginated')]
    print(json.dumps({'status': 'passed', 'cases': results}))


if __name__ == '__main__':
    main()
