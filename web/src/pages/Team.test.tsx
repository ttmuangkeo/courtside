import { screen, within } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { teamPage } from '../test/fixtures'
import { mockApi, renderAt } from '../test/render'

describe('Team page', () => {
  it('team page shows roster with injury badges and recent results', async () => {
    mockApi({ '/api/teams/2': teamPage })
    renderAt('/teams/2')

    expect(await screen.findByRole('heading', { name: 'Boston Celtics' })).toBeTruthy()
    const tatum = screen.getByRole('link', { name: 'Jayson Tatum' })
    expect(tatum.getAttribute('href')).toBe('/players/101')
    const row = tatum.closest('li')!
    expect(within(row).getByText('Out')).toBeTruthy()
    expect(within(row).getByText('Wrist surgery')).toBeTruthy()
    expect(within(row).getByText('SF')).toBeTruthy()
    const white = screen.getByRole('link', { name: 'Derrick White' }).closest('li')!
    expect(within(white).queryByText('Out')).toBeNull()

    const win = screen.getByRole('link', { name: /W 112–104 vs NYK/ })
    expect(win.getAttribute('href')).toBe('/games/401')
    const loss = screen.getByRole('link', { name: /L 99–103 @ DEN/ })
    expect(loss.getAttribute('href')).toBe('/games/390')
  })

  it('empty roster says so', async () => {
    mockApi({ '/api/teams/2': { ...teamPage, roster: [] } })
    renderAt('/teams/2')
    expect(await screen.findByText('No current roster')).toBeTruthy()
  })

  it('unknown team shows not-found message', async () => {
    mockApi({})
    renderAt('/teams/999')
    expect(await screen.findByText('Team not found')).toBeTruthy()
  })
})
