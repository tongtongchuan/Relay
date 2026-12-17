import { useEffect, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { connect, type Connection } from './connection'
import logo from './relay.svg'
import { version } from '../package.json'
import './style.css'

const zh = navigator.language.startsWith('zh')
document.documentElement.lang = zh ? 'zh-CN' : 'en'

const messages = zh ? {
  connecting: '正在连接 Codex',
  ready: 'Codex 已连接',
  failed: '无法连接 Codex',
  waiting: '正在启动内置的 Codex…',
  builtIn: '内置 Codex',
  reconnect: '重新连接',
  retry: '重试',
  missing: '未找到内置的 Codex。请重新安装 Relay 以恢复缺少的文件。',
  storage: '无法打开 Relay 的数据目录。请检查文件夹的写入权限。',
  launch: '无法启动内置的 Codex。请检查应用的运行权限。',
  timeout: 'Codex 启动超时。请重试。',
  protocol: 'Codex 返回了无效的启动信息。请检查安装包是否完整。',
  disconnected: '内置的 Codex 进程已退出。请重新连接。',
  desktop: '请在 Relay 桌面应用中连接 Codex。',
} : {
  connecting: 'Connecting to Codex',
  ready: 'Codex is connected',
  failed: 'Couldn’t connect to Codex',
  waiting: 'Starting the built-in Codex process…',
  builtIn: 'Built-in Codex',
  reconnect: 'Reconnect',
  retry: 'Try again',
  missing: 'The built-in Codex executable is missing. Reinstall Relay to restore it.',
  storage: 'Relay can’t open its data folder. Check that you have write access.',
  launch: 'Codex couldn’t start. Check that your system allows Relay to run it.',
  timeout: 'Codex took too long to start. Try connecting again.',
  protocol: 'Unexpected response from Codex. Check that Relay was installed correctly.',
  disconnected: 'The built-in Codex process stopped. Reconnect to start it again.',
  desktop: 'Open the Relay desktop app to connect to Codex.',
}

function description(connection: Connection) {
  if (connection.state === 'connecting') return messages.waiting
  if (connection.state === 'failed') return messages[connection.reason] ?? messages.launch
  const names: Record<string, string> = { windows: 'Windows', linux: 'Linux', macos: 'macOS' }
  return `${messages.builtIn} ${connection.version}  ·  ${names[connection.platform] ?? connection.platform}`
}

function Illustration() {
  return (
    <svg className="illustration" viewBox="0 0 280 132" fill="none" aria-hidden="true">
      <g stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
        <path className="wire" d="M121 48h32q18 0 18 18v8M100 83v5q0 17 17 17h51" strokeDasharray="3 6"/>
        <g transform="rotate(-8 88 59)">
          <path className="paper" d="M62 29h49q13 0 13 13v29q0 13-13 13H82L65 96V84h-3q-13 0-13-13V42q0-13 13-13Z"/>
          <path d="M67 57h.1m19 0h.1m19 0h.1" strokeWidth="6"/>
        </g>
        <g transform="rotate(7 192 78)">
          <rect x="151" y="46" width="81" height="60" rx="13" fill="currentColor"/>
          <path className="prompt" d="m170 66 11 10-11 10m21-1h16" strokeWidth="3.6"/>
          <circle className="indicator" cx="226" cy="49" r="10" strokeWidth="4"/>
        </g>
        <path d="M179 13v14m-7-7h14M35 78v8m-4-4h8m203-6h8m-4-4v8" />
      </g>
    </svg>
  )
}

function App() {
  const [attempt, setAttempt] = useState(0)
  const [connection, setConnection] = useState<Connection>({ state: 'connecting' })
  useEffect(() => connect(setConnection), [attempt])

  function retry() {
    setConnection({ state: 'connecting' })
    setAttempt(value => value + 1)
  }

  return (
    <>
      <header><img src={logo} width="30" height="30" alt="" />Relay <small>v{version}</small></header>
      <main data-state={connection.state}>
        <Illustration />
        <div role="status" aria-live="polite">
          <h1>{messages[connection.state]}</h1>
          <p>{description(connection)}</p>
        </div>
        <button onClick={retry} disabled={connection.state === 'connecting'}>
          <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M20 11a8 8 0 1 0-2 6M20 5v6h-6"/>
          </svg>
          {connection.state === 'failed' ? messages.retry : messages.reconnect}
        </button>
      </main>
    </>
  )
}

createRoot(document.getElementById('root')!).render(<App />)
