import { screen } from '@testing-library/react'
import { expect, test } from 'vitest'
import { teams } from '../test/fixtures'
import { mockApi, renderAt } from '../test/render'

test('teams lists teams linking to team pages', async () => {
  mockApi({ '/api/teams': teams })
  renderAt('/teams')

  const link = await screen.findByRole('link', { name: /Boston Celtics/ })
  expect(link.getAttribute('href')).toBe('/teams/2')
  expect(screen.getAllByRole('link')).toHaveLength(2 + teams.length)
})
