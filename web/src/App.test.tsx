import { render, screen } from '@testing-library/react'
import { expect, test } from 'vitest'
import App from './App'

test('renders the Courtside heading and coming-soon line', () => {
  render(<App />)

  expect(
    screen.getByRole('heading', { level: 1, name: 'Courtside' }),
  ).toBeTruthy()
  expect(screen.getByText("Tonight's scorecard is coming soon.")).toBeTruthy()
})
