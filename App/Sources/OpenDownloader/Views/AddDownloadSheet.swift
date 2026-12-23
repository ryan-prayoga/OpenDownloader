import AppKit
import CoreBridge
import GlassUI
import SwiftUI
import UniformTypeIdentifiers

struct AddDownloadSheet: View {
    let store: DownloadStore
    @Bindable var ui: UIState

    private var linkCount: Int { URLInput.parse(ui.addText).count }

    private var submitTitle: String {
        if ui.scheduleEnabled { return "Schedule" }
        if ui.videoPages.isEmpty { return "Download" }
        let selectedCount = ui.videoSelections.values.reduce(0) { $0 + $1.count }
        return "Download (\(selectedCount))"
    }

    private var canSubmit: Bool {
        ui.videoInspection == nil && linkCount > 0 && ui.videoPages.allSatisfy {
            !ui.videoSelections[$0.page, default: []].isEmpty
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassMetrics.dialogSpacing) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Add Download").font(.title2.bold())
                Text(ui.videoPages.isEmpty
                    ? "Paste one or more http or https links, one per line."
                    : "Select one or more videos from each page.")
                    .foregroundStyle(.secondary)
            }

            if ui.videoPages.isEmpty {
                // `verbatim`: string biasa diubah SwiftUI menjadi tautan biru, seperti sudah terisi.
                TextField("Links", text: $ui.addText, prompt: Text(verbatim: "https://example.com/file.zip"), axis: .vertical)
                    .lineLimit(3...8)
                    .textFieldStyle(.plain)
                    .onSubmit(submit)
                    .glassBox()
                    .disabled(ui.videoInspection != nil)
            } else {
                videoPicker
            }

            if let error = store.lastError {
                Label(error, systemImage: "exclamationmark.triangle.fill")
                    .font(.callout)
                    .foregroundStyle(.red)
            }

            if ui.videoPages.isEmpty {
                options.disabled(ui.videoInspection != nil)
            }

            HStack(spacing: GlassMetrics.grid) {
                if ui.videoInspection != nil {
                    ProgressView().controlSize(.small)
                    Text("Finding videos…").font(.callout).foregroundStyle(.secondary)
                } else if ui.videoPages.isEmpty {
                    Button("Paste", systemImage: "doc.on.clipboard", action: paste)
                    Button("Import…", systemImage: "doc.text", action: importFile)
                    Text(linkCount == 0 ? "" : "\(linkCount) link\(linkCount == 1 ? "" : "s") found")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                } else {
                    Button("Back") {
                        ui.videoPages = []
                        ui.videoSelections = [:]
                        ui.videoMetadata = [:]
                    }
                }
                Spacer()
                Button("Cancel", role: .cancel) { ui.showAddSheet = false }
                    .keyboardShortcut(.cancelAction)
                Button(submitTitle, action: submit)
                    .keyboardShortcut(.defaultAction)
                    .glassButtons(prominent: true)
                    .disabled(!canSubmit)
            }
        }
        .controlSize(.large)
        .glassButtons()
        .padding(GlassMetrics.dialogInset)
        .frame(width: 500)
        .onAppear {
            store.lastError = nil
            ui.refreshScheduleDate()
        }
        .onDisappear {
            ui.videoInspection?.cancel()
            ui.videoInspection = nil
            ui.videoPages = []
            ui.videoSelections = [:]
            ui.videoMetadata = [:]
        }
    }

    private var videoPicker: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Button("Select All") {
                    ui.videoSelections = Dictionary(uniqueKeysWithValues: ui.videoPages.map { page in
                        (page.page, Set(page.videos.map(\.url)))
                    })
                }
                .disabled(ui.videoPages.allSatisfy { page in
                    ui.videoSelections[page.page, default: []].count == page.videos.count
                })
                Button("Clear Selection") {
                    ui.videoSelections = [:]
                }
                .disabled(ui.videoSelections.values.allSatisfy(\.isEmpty))
            }
            .controlSize(.regular)

            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    ForEach(ui.videoPages) { page in
                        VStack(alignment: .leading, spacing: 6) {
                            Text(page.page.absoluteString)
                                .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                            ForEach(page.videos) { video in
                                videoRow(video, on: page.page)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
            .frame(maxHeight: 230)
        }
        .glassBox()
    }

    private func videoRow(_ video: WebVideoChoice, on page: URL) -> some View {
        let metadata = ui.videoMetadata[video.url]
        let duration = metadata?.duration.map { Formatting.duration(seconds: $0) } ?? "—"
        let size = metadata?.bytes.map {
            let estimate = metadata?.estimatedSize == true ? "≈ " : ""
            let profile = metadata?.sizeProfileHeight.map { " (\($0)p profile)" } ?? ""
            return estimate + Formatting.bytes($0) + profile
        } ?? "—"
        return Toggle(isOn: videoSelection(video.url, on: page)) {
            HStack {
                Text(video.title).lineLimit(1)
                Spacer()
                Text("\(duration) · \(size)")
                    .font(.callout.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .fixedSize()
            }
        }
        .toggleStyle(.checkbox)
        .task(id: video.url) {
            guard ui.videoMetadata[video.url] == nil else { return }
            let metadata = await store.videoMetadata(for: video, on: page, audio: ui.addAudio)
            guard !Task.isCancelled else { return }
            ui.videoMetadata[video.url] = metadata
        }
    }

    private func videoSelection(_ video: URL, on page: URL) -> Binding<Bool> {
        Binding {
            ui.videoSelections[page, default: []].contains(video)
        } set: { selected in
            if selected {
                ui.videoSelections[page, default: []].insert(video)
            } else {
                ui.videoSelections[page, default: []].remove(video)
            }
        }
    }

    /// Pilihan unduhan dalam satu kotak, seperti kelompok di Settings.
    private var options: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Web video links")
                Spacer()
                Picker("Web video links", selection: $ui.addAudio) {
                    Text("Video").tag(AudioFormat?.none)
                    Text("Audio (M4A)").tag(AudioFormat?.some(.m4a))
                    Text("Audio (MP3)").tag(AudioFormat?.some(.mp3))
                }
                .labelsHidden()
                .pickerStyle(.segmented)
                .fixedSize()
                .disabled(ui.scheduleEnabled)
                .help("Applies to YouTube and similar video pages. Other links download normally.")
            }

            Divider()

            HStack {
                Toggle("Start at", isOn: $ui.scheduleEnabled)
                    .toggleStyle(.checkbox)
                Spacer()
                DatePicker("Start time", selection: $ui.scheduleDate, in: Date()..., displayedComponents: [.date, .hourAndMinute])
                    .labelsHidden()
                    .disabled(!ui.scheduleEnabled)
            }
        }
        .glassBox()
    }

    private func paste() {
        guard let text = NSPasteboard.general.string(forType: .string) else { return }
        ui.addText = text
    }

    /// Tambahkan daftar tautan dari berkas teks (satu per baris), maksimal 5 MB.
    private func importFile() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.plainText, .commaSeparatedText, .text]
        panel.allowsMultipleSelection = false
        panel.prompt = "Import"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            let text = try TextImport.read(url, maxBytes: 5 * 1024 * 1024)
            ui.addText = ui.addText.isEmpty ? text : ui.addText + "\n" + text
            store.lastError = nil
        } catch TextImport.ImportError.tooLarge {
            store.lastError = "That file is too large (limit 5 MB)."
        } catch {
            store.lastError = "Could not read the file: \(error.localizedDescription)"
        }
    }

    private func submit() {
        guard canSubmit else { return }
        if ui.scheduleEnabled {
            closeIfAccepted(store.schedule(text: ui.addText, at: ui.scheduleDate))
        } else if ui.videoPages.isEmpty {
            let text = ui.addText
            let audio = ui.addAudio
            store.lastError = nil
            ui.videoInspection = Task {
                let pages = await store.videoPages(in: text)
                guard !Task.isCancelled else { return }
                ui.videoInspection = nil
                if pages.isEmpty {
                    closeIfAccepted(store.addLinks(from: text, audio: audio))
                } else {
                    ui.videoPages = pages
                }
            }
        } else {
            let selected = ui.videoPages.map { page in
                let urls = ui.videoSelections[page.page, default: []]
                return (page.page, page.videos.filter { urls.contains($0.url) })
            }
            closeIfAccepted(store.addLinks(
                from: ui.addText, audio: ui.addAudio, selectedVideos: Dictionary(uniqueKeysWithValues: selected)))
        }
    }

    private func closeIfAccepted(_ accepted: Int) {
        if accepted > 0 {
            ui.addText = ""
            ui.scheduleEnabled = false
            ui.addAudio = nil
            ui.showAddSheet = false
        }
    }
}
