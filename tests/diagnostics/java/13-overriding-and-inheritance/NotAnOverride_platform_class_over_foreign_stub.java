//! release: 8
//! compilation: J33005 J33006 J33007
//! tests: J13012 overrides-platform-class-over-foreign-stub
//! from: netty/transport-sctp/src/test/java/io/netty/handler/codec/sctp/SctpMessageCompletionHandlerTest.java
//! verdict: javac 27.0.1.1 reject h=b1a8c63330130a7c compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.method.does.not.override.superclass@38:5
// ===== file: sctp/com/sun/nio/sctp/MessageInfo.java =====
// MODULE: :sctp ->
package com.sun.nio.sctp;

public class MessageInfo {}
// ===== file: sctp/com/sun/nio/sctp/Association.java =====
// MODULE: :sctp ->
package com.sun.nio.sctp;

public class Association {}
// ===== file: app/Info.java =====
// MODULE: :app -> :sctp
import com.sun.nio.sctp.Association;
import com.sun.nio.sctp.MessageInfo;
import java.net.SocketAddress;

abstract class Info extends MessageInfo {
    @Override
    public SocketAddress address() {
        return null;
    }

    @Override
    public Association association() {
        return null;
    }

    @Override
    public MessageInfo streamNumber(int i) {
        return this;
    }

    @Override //~ J13012 overrides-platform-class-over-foreign-stub
    public MessageInfo priority(int i) {
        return this;
    }
}
