import AppKit
import CoreBridge
import GlassUI
import SwiftUI
import UniformTypeIdentifiers

struct AddDownloadSheet: View {
    let store: DownloadStore
    @Bindable var ui: UIState

    private var linkCount: Int { URLInput.parse(ui.addText).count }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassMetrics.dialogSpacing) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Add Download").font(.title2.bold())
                Text("Paste one or more http or https links, one per line.")
                    .foregroundStyle(.secondary)
            }

            TextField("https://example.com/file.zip", text: $ui.addText, axis: .vertical)
                .lineLimit(3...8)
                .textFieldStyle(.plain)
                .onSubmit(submit)
                .glassBox()

            if let error = store.lastError {
                Label(error, systemImage: "exclamationmark.triangle.fill")
                    .font(.callout)
                    .foregroundStyle(.red)
            }

            options

            HStack(spacing: GlassMetrics.grid) {
                Button("Paste", systemImage: "doc.on.clipboard", action: paste)
                Button("Import…", systemImage: "doc.text", action: importFile)
                Text(linkCount == 0 ? "" : "\(linkCount) link\(linkCount == 1 ? "" : "s") found")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                Spacer()
                Button("Cancel", role: .cancel) { ui.showAddSheet = false }
                    .keyboardShortcut(.cancelAction)
                Button(ui.scheduleEnabled ? "Schedule" : "Download", action: submit)
                    .keyboardShortcut(.defaultAction)
                    .glassButtons(prominent: true)
                    .disabled(linkCount == 0)
            }
        }
        .controlSize(.large)
        .glassButtons()
        .padding(GlassMetrics.dialogInset)
        .frame(width: 500)
        .onAppear { store.lastError = nil }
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
                DatePicker("Start time", selection: $ui.scheduleDate, displayedComponents: [.date, .hourAndMinute])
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
        guard linkCount > 0 else { return }
        let accepted = ui.scheduleEnabled
            ? store.schedule(text: ui.addText, at: ui.scheduleDate)
            : store.addLinks(from: ui.addText, audio: ui.addAudio)
        if accepted > 0 {
            ui.addText = ""
            ui.scheduleEnabled = false
            ui.addAudio = nil
            ui.showAddSheet = false
        }
    }
}
