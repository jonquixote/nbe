import Foundation

/// When the board reads the show again (`show.getState`; v0.4.46 row 40).
/// Under a drag the show changes thirty times a second, and a command and the
/// change it made both ask for it. So there is one reading at a time, those who
/// ask while one is under way share the next, and what only follows a change
/// waits until the last one is a tenth of a second old. The last change is
/// always read.
@MainActor
final class ShowReader {
    static let pace: Duration = .milliseconds(100)

    private let pace: Duration
    private let read: @MainActor () async -> Void
    private var running: Task<Void, Never>?
    private var next: Task<Void, Never>?
    private var due: Task<Void, Never>?
    private var began: ContinuousClock.Instant?
    /// Readings so far.
    private(set) var count = 0

    init(pace: Duration = pace, _ read: @escaping @MainActor () async -> Void) {
        self.pace = pace
        self.read = read
    }

    /// Read it now. Returns after a reading that began after this was asked.
    func now() async {
        if let next { return await next.value }
        let before = running
        let mine = Task {
            await before?.value
            running = next
            next = nil
            // It has every change there was up to here.
            due?.cancel()
            due = nil
            began = .now
            count += 1
            await read()
        }
        next = mine
        await mine.value
    }

    /// The show changed: read it soon.
    func soon() {
        guard due == nil, next == nil else { return }
        let at = began.map { $0 + pace }
        due = Task {
            if let at { try? await Task.sleep(until: at, clock: .continuous) }
            guard !Task.isCancelled else { return }
            due = nil
            await now()
        }
    }
}
