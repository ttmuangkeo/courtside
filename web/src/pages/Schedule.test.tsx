import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, test } from 'vitest'
import { finalGame, schedule } from '../test/fixtures'
import { mockApi, renderAt } from '../test/render'

test('schedule shows games with teams, local tip time and final score', async () => {
  mockApi({ '/api/schedule': schedule })
  renderAt('/')

  const final = await screen.findByRole('link', { name: /NYK @ BOS/ })
  expect(final.getAttribute('href')).toBe('/games/401')
  expect(within(final).getByText('104')).toBeTruthy()
  expect(within(final).getByText('112')).toBeTruthy()
  expect(within(final).getByText('Final')).toBeTruthy()
  expect(within(final).getByText('TD Garden').classList.contains('muted')).toBe(true)

  const upcoming = screen.getByRole('link', { name: /LAL @ DEN/ })
  expect(upcoming.getAttribute('href')).toBe('/games/402')
  const tip = new Date('2026-12-09T03:00:00Z').toLocaleTimeString([], {
    hour: 'numeric',
    minute: '2-digit',
  })
  expect(within(upcoming).getByText(tip)).toBeTruthy()
})

test('schedule prev/next links use response dates', async () => {
  mockApi({ '/api/schedule': schedule })
  renderAt('/')

  const prev = await screen.findByRole('link', { name: /Previous/ })
  const next = screen.getByRole('link', { name: /Next/ })
  expect(prev.getAttribute('href')).toBe('/day/2026-12-07')
  expect(next.getAttribute('href')).toBe('/day/2026-12-09')
})

test('schedule requests the date in the URL', async () => {
  const fetchMock = mockApi({
    '/api/schedule?date=2026-12-07': {
      ...schedule,
      date: '2026-12-07',
      prev_date: '2026-12-06',
      next_date: '2026-12-08',
      games: [finalGame],
    },
  })
  renderAt('/day/2026-12-07')

  await screen.findByRole('link', { name: /NYK @ BOS/ })
  expect(fetchMock).toHaveBeenCalledWith('/api/schedule?date=2026-12-07')
})

test('schedule empty day says so', async () => {
  mockApi({ '/api/schedule': { ...schedule, games: [] } })
  renderAt('/')

  expect(await screen.findByText('No games on this date')).toBeTruthy()
})

test('schedule error shows retry', async () => {
  const user = userEvent.setup()
  mockApi({
    '/api/schedule': Response.json({ error: 'boom' }, { status: 500 }),
  })
  renderAt('/')

  const retry = await screen.findByRole('button', { name: 'Retry' })
  mockApi({ '/api/schedule': schedule })
  await user.click(retry)
  expect(await screen.findByRole('link', { name: /NYK @ BOS/ })).toBeTruthy()
})
