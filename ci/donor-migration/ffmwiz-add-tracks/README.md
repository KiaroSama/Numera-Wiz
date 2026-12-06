# FFmWiz strict track-addition compatibility

FFmWiz checks external audio and subtitle codecs against the primary video's container before choosing an output. It accepts AAC in MP4 and rejects SRT for that route. It sends compatible additions to its stream-copy builder. The hosted gate checks that decision and the order and wording of rejected-track diagnostics.

The workflow verifies the original mode, compatibility function, audio and subtitle allowed-codec functions, and MP4-family constant at donor revision `661a0d240ee29ca7cda496b635ae8c50e43d916b`. The typed adapter runs the original compatibility functions against two external file inventories. Cases include casing, multiple tracks per input, unknown codecs, original extensions, and the donor's permissive Matroska policy.

These cases compare compatibility decisions. Actual packet, clock, metadata and disposition preservation for each Numera Wiz output profile requires an owner media fixture on the bundled components.
