import { expect, test, type Page } from '@playwright/test'

async function addProvider(page: Page, name: string) {
  await page.getByRole('button', { name: 'Add provider' }).click()
  const form = page.getByRole('dialog')
  await form.getByLabel('Provider name').fill(name)
  await form.getByLabel('Base URL').fill('https://' + name + '.example.org/v1')
  await form.getByLabel('API key').fill('synthetic')
  await form.getByLabel('Model IDs').fill('vision')
  await form.getByRole('button', { name: 'Save' }).click()
  await expect(form).toHaveCount(0)
}

test.beforeEach(async ({ page }) => {
  await page.goto('/tests/browser/')
  await expect(page.getByRole('heading', { name: 'Choose a workspace' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'New chat' })).toBeDisabled()
  await page.getByRole('button', { name: 'Choose folder' }).click()
  await expect(page.getByRole('button', { name: '项目 A', exact: true })).toBeVisible()
  await addProvider(page, 'alpha')
})

test('an image and an approval stay with the first chat while a second provider streams', async ({ page }) => {
  await page.getByRole('button', { name: 'Providers', exact: true }).click()
  await addProvider(page, 'beta')
  const message = page.getByRole('textbox', { name: 'Message Codex' })
  const image = await page.evaluate(() => {
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = 2
    return canvas.toDataURL().split(',')[1]
  })
  await page.locator('input[type=file]').setInputFiles({
    name: 'sample.png', mimeType: 'image/png', buffer: Buffer.from(image, 'base64'),
  })
  await page.getByRole('button', { name: 'Preview image 1' }).click()
  await expect(page.getByRole('dialog').getByRole('img')).toBeVisible()
  await page.keyboard.press('Escape')
  await message.fill('First message')
  await message.press('Enter')
  await expect(message).toHaveAttribute('readonly')
  await page.getByRole('combobox', { name: 'Provider', exact: true }).selectOption('beta')
  await expect(page.getByText('First message', { exact: true })).toHaveCount(1)
  await expect(page.getByRole('img', { name: 'Image 1' })).toHaveCount(0)
  await message.fill('Second message')
  await message.press('Enter')
  await expect(message).toHaveAttribute('readonly')

  const requests = await page.evaluate(() => window.relayTest.submissions)
  expect(requests).toMatchObject([
    { workspaceId: 'local', text: 'First message', providerId: 'alpha', model: 'vision', images: [expect.any(String)] },
    { workspaceId: 'local', text: 'Second message', providerId: 'beta', model: 'vision' },
  ])
  const [first, second] = requests
  expect(second.threadId).toBeUndefined()
  expect(second.images).toBeUndefined()
  await page.evaluate(([a, b]) => {
    const { report } = window.relayTest
    report(a.attempt, { type: 'approval', prompt: { token: 'first-only', kind: 'command', details: 'printf test' } })
    report(b.attempt, { type: 'delta', itemId: 'reply', delta: 'Beta streaming' })
  }, requests)
  const row = page.getByRole('button', { name: /First message/ })
  await expect(row).toContainText('Waiting for approval')
  await expect(page.getByText('Beta streaming')).toBeVisible()
  await expect(page.getByText('printf test')).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(page.getByRole('button', { name: /Second message/ })).toContainText('Stopped')
  await row.click()
  await expect(page.getByText('printf test')).toBeVisible()
  await page.getByRole('button', { name: 'Allow once' }).click()
  expect(await page.evaluate(() => window.relayTest.decisions)).toEqual([
    { attempt: first.attempt, token: 'first-only', allow: true },
  ])
  await page.evaluate(attempt => {
    window.relayTest.report(attempt, { type: 'message', itemId: 'reply', text: 'Alpha finished' })
    window.relayTest.report(attempt, { type: 'completed' })
  }, first.attempt)
  await expect(row).toContainText('Completed')
  await expect(page.getByText('Alpha finished')).toBeVisible()
  await expect(page.getByText('Beta streaming')).toHaveCount(0)
})

test('keyboard navigation and preferences preserve a draft', async ({ page }) => {
  const message = page.getByRole('textbox')
  const primary = await page.evaluate(() => /Mac/i.test(navigator.platform) ? 'Meta' : 'Control')
  await message.fill('Keep this draft')
  await page.keyboard.press(primary + '+Shift+s')
  await expect(page.getByRole('complementary')).toHaveCount(0)
  await page.keyboard.press(primary + '+,')
  const settings = page.getByRole('dialog')
  await settings.getByLabel('Appearance').selectOption('dark')
  await settings.getByLabel('Language').selectOption('zh')
  await page.keyboard.press('Escape')
  await expect(page.locator('html')).toHaveAttribute('lang', 'zh-CN')
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
  await expect(message).toHaveValue('Keep this draft')
  await expect(message).toBeFocused()
  await page.reload()
  await expect(page.locator('html')).toHaveAttribute('lang', 'zh-CN')
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
})
