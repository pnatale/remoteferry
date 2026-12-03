import AVFoundation
import CoreMedia
import UIKit

/// Feeds the host's H.264 stream (Annex-B access units from the Rust core) to
/// an `AVSampleBufferDisplayLayer`, which decodes in hardware. The same layer
/// is the source of Picture in Picture.
///
/// `decode` is called on the core's network thread; all buffer work happens on
/// a private serial queue.
final class VideoDecoder: @unchecked Sendable {
    let layer = AVSampleBufferDisplayLayer()
    /// Main thread: the stream's pixel size changed (first frame, monitor switch).
    var onSize: ((CGSize) -> Void)?
    /// Main thread: the first picture is on screen.
    var onFirstFrame: (() -> Void)?
    /// Any thread: the decoder lost track and needs a keyframe.
    var onNeedKeyframe: (() -> Void)?

    private let queue = DispatchQueue(label: "rf.video", qos: .userInteractive)
    private var format: CMVideoFormatDescription?
    private var sps = Data(), pps = Data()
    private var size = CGSize.zero
    private var shown = false
    private var waitingForKeyframe = true

    init() {
        layer.videoGravity = .resize
        layer.backgroundColor = UIColor.black.cgColor
    }

    func decode(_ au: Data, rtpTimestamp: UInt32, keyframe: Bool) {
        queue.async { self.process(au, ts: rtpTimestamp, keyframe: keyframe) }
    }

    /// After coming back from the background: start clean on the next keyframe.
    func reset() {
        queue.async {
            self.layer.sampleBufferRenderer.flush()
            self.waitingForKeyframe = true
            self.onNeedKeyframe?()
        }
    }

    private func process(_ au: Data, ts: UInt32, keyframe: Bool) {
        let renderer = layer.sampleBufferRenderer
        if renderer.status == .failed || renderer.requiresFlushToResumeDecoding {
            renderer.flush()
            waitingForKeyframe = true
            onNeedKeyframe?()
        }
        if waitingForKeyframe && !keyframe { return }

        var nals: [Data] = []
        var newParams = false
        for nal in Self.split(au) {
            guard let header = nal.first else { continue }
            switch header & 0x1F {
            case 7: if nal != sps { sps = nal; newParams = true }
            case 8: if nal != pps { pps = nal; newParams = true }
            case 9: continue // access unit delimiter
            default: nals.append(nal)
            }
        }
        if newParams || format == nil, !sps.isEmpty, !pps.isEmpty {
            makeFormat()
        }
        guard let format, !nals.isEmpty, let sample = Self.sample(nals, format: format, ts: ts) else { return }
        waitingForKeyframe = false
        renderer.enqueue(sample)
        if !shown {
            shown = true
            DispatchQueue.main.async { self.onFirstFrame?() }
        }
    }

    private func makeFormat() {
        var desc: CMFormatDescription?
        let status = sps.withUnsafeBytes { s in
            pps.withUnsafeBytes { p in
                let ptrs = [s.bindMemory(to: UInt8.self).baseAddress!, p.bindMemory(to: UInt8.self).baseAddress!]
                let sizes = [sps.count, pps.count]
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: kCFAllocatorDefault, parameterSetCount: 2, parameterSetPointers: ptrs,
                    parameterSetSizes: sizes, nalUnitHeaderLength: 4, formatDescriptionOut: &desc)
            }
        }
        guard status == noErr, let desc else { return }
        format = desc
        let dims = CMVideoFormatDescriptionGetDimensions(desc)
        let newSize = CGSize(width: Int(dims.width), height: Int(dims.height))
        if newSize != size {
            size = newSize
            DispatchQueue.main.async { self.onSize?(newSize) }
        }
    }

    /// Split an Annex-B buffer on 3- and 4-byte start codes.
    static func split(_ data: Data) -> [Data] {
        let bytes = [UInt8](data)
        var units: [Data] = []
        var start = -1
        var i = 0
        while i + 2 < bytes.count {
            if bytes[i] == 0, bytes[i + 1] == 0, bytes[i + 2] == 1 {
                if start >= 0 {
                    var end = i
                    if end > start, bytes[end - 1] == 0 { end -= 1 }
                    units.append(Data(bytes[start..<end]))
                }
                i += 3
                start = i
            } else {
                i += 1
            }
        }
        if start >= 0, start < bytes.count { units.append(Data(bytes[start...])) }
        return units
    }

    /// AVCC (4-byte length prefixes) sample shown as soon as it is decoded.
    private static func sample(_ nals: [Data], format: CMVideoFormatDescription, ts: UInt32) -> CMSampleBuffer? {
        var avcc = Data()
        for nal in nals {
            var len = UInt32(nal.count).bigEndian
            avcc.append(Data(bytes: &len, count: 4))
            avcc.append(nal)
        }
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator: kCFAllocatorDefault, memoryBlock: nil,
                                                 blockLength: avcc.count, blockAllocator: kCFAllocatorDefault,
                                                 customBlockSource: nil, offsetToData: 0, dataLength: avcc.count,
                                                 flags: 0, blockBufferOut: &block) == noErr, let block else { return nil }
        let copied = avcc.withUnsafeBytes {
            CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: avcc.count)
        }
        guard copied == noErr else { return nil }
        var timing = CMSampleTimingInfo(duration: .invalid,
                                        presentationTimeStamp: CMTime(value: CMTimeValue(ts), timescale: 90_000),
                                        decodeTimeStamp: .invalid)
        var size = avcc.count
        var sample: CMSampleBuffer?
        guard CMSampleBufferCreateReady(allocator: kCFAllocatorDefault, dataBuffer: block, formatDescription: format,
                                        sampleCount: 1, sampleTimingEntryCount: 1, sampleTimingArray: &timing,
                                        sampleSizeEntryCount: 1, sampleSizeArray: &size, sampleBufferOut: &sample) == noErr,
              let sample else { return nil }
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: true),
           CFArrayGetCount(attachments) > 0 {
            let dict = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(dict, Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                                 Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
        }
        return sample
    }
}
