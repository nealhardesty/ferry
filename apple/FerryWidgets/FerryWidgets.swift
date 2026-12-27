import ActivityKit
import SwiftUI
import WidgetKit

/// Ferry's widget extension (SPEC §19.1). In this phase it holds one thing:
/// the Live Activity of a running sync. The Home Screen and Lock Screen
/// widgets join it in phase 6 (SPEC §21.5).
@main
struct FerryWidgets: WidgetBundle {
    var body: some Widget {
        SyncLiveActivity()
    }
}

struct SyncLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: SyncActivityAttributes.self) { context in
            SyncActivityLockScreen(attributes: context.attributes, state: context.state, isStale: context.isStale)
                .widgetURL(context.attributes.link)
                .activityBackgroundTint(nil)
        } dynamicIsland: { context in
            let words = SyncActivityWords(state: context.state, isStale: context.isStale)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    Label {
                        Text(verbatim: context.attributes.name).lineLimit(1)
                    } icon: {
                        Image(systemName: words.symbol)
                    }
                    .font(.headline)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Text(verbatim: words.count).font(.subheadline).monospacedDigit().foregroundStyle(.secondary)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(verbatim: words.line).font(.subheadline).lineLimit(2)
                        if words.showsProgress { SyncActivityBar(state: context.state) }
                        if words.canStop {
                            Button(intent: StopSyncIntent(syncId: context.attributes.syncId)) {
                                Label("Stop", systemImage: "stop.fill")
                            }
                            .tint(.red)
                        }
                    }
                }
            } compactLeading: {
                Image(systemName: words.symbol)
            } compactTrailing: {
                Text(verbatim: words.short).monospacedDigit()
            } minimal: {
                Image(systemName: words.symbol)
            }
            .widgetURL(context.attributes.link)
        }
    }
}

/// The Lock Screen and the banner: name, phase, counts, progress, Stop.
struct SyncActivityLockScreen: View {
    let attributes: SyncActivityAttributes
    let state: SyncActivityAttributes.ContentState
    let isStale: Bool

    var body: some View {
        let words = SyncActivityWords(state: state, isStale: isStale)
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Label {
                    Text(verbatim: attributes.name).lineLimit(1)
                } icon: {
                    Image(systemName: words.symbol)
                }
                .font(.headline)
                Spacer()
                Text(verbatim: words.count).font(.subheadline).monospacedDigit().foregroundStyle(.secondary)
            }
            Text(verbatim: words.line).font(.subheadline).lineLimit(2)
            if words.showsProgress { SyncActivityBar(state: state) }
            if words.canStop {
                Button(intent: StopSyncIntent(syncId: attributes.syncId)) {
                    Label("Stop", systemImage: "stop.fill")
                }
                .tint(.red)
            }
        }
        .padding()
    }
}

struct SyncActivityBar: View {
    let state: SyncActivityAttributes.ContentState

    var body: some View {
        if let fraction = state.fraction {
            ProgressView(value: fraction)
        } else {
            // Comparing the sides: there is no total yet to be a part of.
            ProgressView(value: 0).opacity(0.4)
        }
    }
}
