// Two loopback Responses routes for testing installed applications with synthetic data.
import { randomUUID } from 'node:crypto'
import { createServer } from 'node:http'

function respond(res, body, provider) {
  const input = body.input
  const latest = input.findLastIndex(item => item.role === 'user')
  const content = input[latest]?.content ?? []
  const text = content.find(item => item.type === 'input_text')?.text ?? ''
  const image = content.some(item => item.type === 'input_image')
  const result = input.slice(latest + 1).find(item => item.type === 'function_call_output')
  const ask = text === 'approve' && !result
  const slow = text.includes('slow')
  const marker = input.some(item => item.role === 'user' && JSON.stringify(item).includes(provider + '_ONLY'))
  const summary = [provider, body.model, marker ? 'marker present' : 'no marker', image ? 'image' : 'text'].join(' / ')
  console.log(summary)
  const reply = summary + (result ? ' / decision received' : ' / done')
  const item = ask ? {
    id: 'fc_' + randomUUID(), type: 'function_call', call_id: 'call_' + randomUUID(),
    name: 'exec_command', status: 'completed',
    arguments: JSON.stringify({
      cmd: 'echo Relay-approval-test', sandbox_permissions: 'require_escalated',
      justification: 'Print the fixed Relay test string?',
    }),
  } : {
    id: 'msg_' + randomUUID(), type: 'message', role: 'assistant', status: 'completed',
    content: [{ type: 'output_text', text: reply, annotations: [] }],
  }
  const response = { id: 'resp_' + randomUUID(), object: 'response', model: body.model }
  let sequence = 0
  function emit(type, fields) {
    const data = JSON.stringify({ type, sequence_number: sequence++, ...fields })
    res.write('event: ' + type + '\ndata: ' + data + '\n\n')
  }
  res.writeHead(200, { 'Content-Type': 'text/event-stream' })
  emit('response.created', { response: { ...response, status: 'in_progress', output: [] } })
  emit('response.output_item.added', {
    output_index: 0, item: { ...item, status: 'in_progress', ...(ask ? { arguments: '' } : { content: [] }) },
  })
  const delta = part => emit('response.output_text.delta', {
    output_index: 0, content_index: 0, item_id: item.id, delta: part,
  })
  if (!ask) delta(summary)
  function finish() {
    if (!ask) delta(reply.slice(summary.length))
    emit('response.output_item.done', { output_index: 0, item })
    emit('response.completed', { response: {
      ...response, status: 'completed', output: [item], usage: { input_tokens: 10, output_tokens: 5, total_tokens: 15 },
    } })
    res.end()
  }
  if (!slow) return finish()
  const timer = setTimeout(finish, 30000)
  res.on('close', () => clearTimeout(timer))
}

export function testProviders() {
  return createServer(async (req, res) => {
    const provider = req.url.match(/^\/(A|B)\/v1\/responses$/)?.[1]
    if (!provider || req.method !== 'POST') return res.writeHead(404).end()
    if (req.headers.authorization !== 'Bearer synthetic-' + provider) {
      console.error('Unexpected test key for ' + provider)
      return res.writeHead(401).end()
    }
    try {
      let raw = ''
      req.setEncoding('utf8')
      for await (const chunk of req) {
        raw += chunk
        if (raw.length > 32 * 1024 * 1024) return res.writeHead(413).end()
      }
      const body = JSON.parse(raw)
      if (!Array.isArray(body.input) || !['vision', 'alternate'].includes(body.model)) {
        return res.writeHead(400).end()
      }
      const other = provider === 'A' ? 'B_ONLY' : 'A_ONLY'
      if (body.input.some(item => item.role === 'user' && JSON.stringify(item).includes(other))) {
        console.error('Cross-provider marker at ' + provider)
        return res.writeHead(400).end()
      }
      respond(res, body, provider)
    } catch {
      res.writeHead(400).end()
    }
  })
}

if (import.meta.main) {
  const server = testProviders()
  server.listen(0, '127.0.0.1', () => {
    for (const id of ['A', 'B']) {
      console.log(`${id}  http://127.0.0.1:${server.address().port}/${id}/v1  synthetic-${id}  vision,alternate`)
    }
  })
}
