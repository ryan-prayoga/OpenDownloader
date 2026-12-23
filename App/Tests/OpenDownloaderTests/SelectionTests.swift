import CoreBridge
import Foundation
import Testing

@testable import OpenDownloader

@Suite("Pilih banyak")
struct SelectionTests {
    /// Empat unduhan (id 1...4). Daftar menampilkan yang terbaru di atas: 4, 3, 2, 1.
    private func makeStore() -> (DownloadStore, FakeEngine) {
        let engine = FakeEngine()
        let store = DownloadStore(
            engine: engine, downloadsFolder: URL(fileURLWithPath: "/tmp/dl"), fileExists: { _ in false })
        for name in ["a.mp4", "b.zip", "c.mp4", "d.zip"] { store.add(urlString: "https://x.com/\(name)") }
        return (store, engine)
    }

    @Test("a plain click selects one; the inspector follows only a single selection")
    func replace() {
        let (store, _) = makeStore()
        store.select(1)
        store.select(3)
        #expect(store.selectedIDs == [3])
        #expect(store.selectedItem?.id == 3)
        store.select(1, .toggle)
        #expect(store.selectedIDs == [1, 3])
        #expect(store.selectedItem == nil)
        store.select(3, .toggle)
        #expect(store.selectedIDs == [1])
    }

    @Test("shift-click selects the range in the order shown")
    func range() {
        let (store, _) = makeStore()
        store.select(4)
        store.select(2, .range)
        #expect(store.selectedIDs == [4, 3, 2])
        // Jangkar tetap, jadi rentang bisa dipersempit.
        store.select(3, .range)
        #expect(store.selectedIDs == [4, 3])
    }

    @Test("in selection mode a plain click ticks and unticks")
    func selectionMode() {
        let (store, _) = makeStore()
        store.startSelecting()
        store.select(1)
        store.select(2)
        #expect(store.selectedIDs == [1, 2])
        store.select(1)
        #expect(store.selectedIDs == [2])
        #expect(store.showsSelectionBar)
        store.endSelecting()
        #expect(!store.isSelecting && store.selectedIDs.isEmpty && !store.showsSelectionBar)
    }

    @Test("the selection bar also appears for a multi-selection made with modifier clicks")
    func barWithoutMode() {
        let (store, _) = makeStore()
        store.select(1)
        #expect(!store.showsSelectionBar)
        store.select(2, .toggle)
        #expect(store.showsSelectionBar)
    }

    @Test("select all and delete never reach downloads hidden by the sidebar filter")
    func onlyVisible() throws {
        let (store, _) = makeStore()
        store.select(2)  // b.zip
        store.selection = .category(.video)
        #expect(store.selectedIDs.isEmpty, "yang tidak lagi tampil tidak tetap bertanda")
        store.selectAllVisible()
        #expect(store.selectedIDs == [1, 3])
        let request = try #require(store.deletionRequestForSelection())
        #expect(Set(request.downloadIDs) == [1, 3])
    }

    @Test("an item that leaves the filter by changing state is not deleted")
    func stateChangeHides() throws {
        let (store, engine) = makeStore()
        store.selection = .downloading
        store.selectAllVisible()
        engine.update(2, state: .completed)
        store.refresh()
        #expect(store.selectedVisibleCount == 3)
        let request = try #require(store.deletionRequestForSelection())
        #expect(Set(request.downloadIDs) == [1, 3, 4])
    }

    @Test("deleting the selection removes just those and leaves selection mode")
    func delete() throws {
        let (store, engine) = makeStore()
        store.startSelecting()
        store.select(2)
        store.select(4)
        let request = try #require(store.deletionRequestForSelection())
        #expect(request.title == "Remove 2 downloads from the list?")
        store.delete(request, trashFiles: false)
        #expect(store.items.map(\.id) == [1, 3])
        #expect(engine.calls.contains("cancel 2") && engine.calls.contains("cancel 4"))
        #expect(!store.isSelecting && store.selectedIDs.isEmpty)
    }

    @Test("once everything shown is ticked, deselect all unticks it and stays in selection mode")
    func deselectAll() {
        let (store, _) = makeStore()
        store.selection = .category(.video)
        store.select(1)
        #expect(!store.allVisibleSelected)
        store.select(3, .toggle)
        #expect(store.allVisibleSelected, "yang tersembunyi tidak dihitung")
        // Bar muncul lewat ⌘-klik, tanpa mode pilih: tidak boleh menghilang saat tanda dilepas.
        store.deselectAll()
        #expect(store.selectedIDs.isEmpty && !store.allVisibleSelected)
        #expect(store.isSelecting && store.showsSelectionBar)
    }

    @Test("an empty list never counts as all selected")
    func emptyListIsNotAllSelected() {
        let (store, _) = makeStore()
        store.selection = .failed
        #expect(!store.allVisibleSelected)
    }

    @Test("nothing selected means nothing to delete")
    func empty() {
        let (store, _) = makeStore()
        store.startSelecting()
        #expect(store.deletionRequestForSelection() == nil)
    }
}
