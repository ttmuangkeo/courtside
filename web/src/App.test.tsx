import { screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, test } from 'vitest'
import { schedule, teams } from './test/fixtures'
import { mockApi, renderAt } from './test/render'

test('top bar navigates between schedule and teams', async () => {
  const user = userEvent.setup()
  mockApi({ '/api/schedule': schedule, '/api/teams': teams })
  renderAt('/')

  await screen.findByRole('link', { name: /NYK @ BOS/ })
  await user.click(screen.getByRole('link', { name: 'Teams' }))
  expect(await screen.findByRole('link', { name: /Boston Celtics/ })).toBeTruthy()
  await user.click(screen.getByRole('link', { name: 'Courtside' }))
  expect(await screen.findByRole('link', { name: /NYK @ BOS/ })).toBeTruthy()
})
