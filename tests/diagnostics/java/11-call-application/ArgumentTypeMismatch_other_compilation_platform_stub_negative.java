//! release: 8
//! compilation: J33005 J33006 J33007
//! tests: J11003 subtype-of-platform-class-in-another-compilation
//! from: netty/transport-sctp/src/test/java/io/netty/handler/codec/sctp/SctpMessageCompletionHandlerTest.java
//! verdict: javac 27.0.1.1 accept h=745c21ddcd5606e4 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.option.obsolete.target@0:0
// ===== file: main/com/sun/nio/sctp/MessageInfo.java =====
// MODULE: :main ->
package com.sun.nio.sctp;

public class MessageInfo {}
// ===== file: main/api/SctpMessage.java =====
// MODULE: :main ->
package api;

import com.sun.nio.sctp.MessageInfo;
import java.util.List;

public class SctpMessage {
    public final MessageInfo info;
    public SctpMessage(MessageInfo info) { this.info = info; }
    public MessageInfo get() { return info; }
    public static <M extends MessageInfo> M first(List<M> infos) { return infos.get(0); }
}
// ===== file: test/TestMessageInfo.java =====
// MODULE: :test -> :main
import api.SctpMessage;
import com.sun.nio.sctp.Association;
import com.sun.nio.sctp.MessageInfo;
import java.net.SocketAddress;
import java.util.List;

class TestMessageInfo extends MessageInfo {
    @Override public int bytes() { return 1; }
    @Override public boolean isComplete() { return true; }
    public SocketAddress address() { return null; }
    public Association association() { return null; }
    public MessageInfo complete(boolean value) { return this; }
    public boolean isUnordered() { return false; }
    public MessageInfo unordered(boolean value) { return this; }
    public int payloadProtocolID() { return 0; }
    public MessageInfo payloadProtocolID(int value) { return this; }
    public int streamNumber() { return 0; }
    public MessageInfo streamNumber(int value) { return this; }
    public long timeToLive() { return 0; }
    public MessageInfo timeToLive(long value) { return this; }

    int read(List<TestMessageInfo> infos) {
        SctpMessage msg = new SctpMessage(new TestMessageInfo());
        TestMessageInfo first = SctpMessage.first(infos);
        return msg.info.bytes() + msg.get().bytes() + first.bytes();
    }
}
