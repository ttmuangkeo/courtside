export function Loading() {
  return <p className="state" role="status">Loading…</p>
}

export function Empty({ message }: { message: string }) {
  return <p className="state">{message}</p>
}

export function ErrorState({ error, onRetry }: { error: Error; onRetry: () => void }) {
  return (
    <div className="state" role="alert">
      <p>{error.message}</p>
      <button type="button" onClick={onRetry}>
        Retry
      </button>
    </div>
  )
}
