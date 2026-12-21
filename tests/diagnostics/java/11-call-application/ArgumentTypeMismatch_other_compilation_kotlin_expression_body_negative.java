//! release: 8
//! compilation: J33005 J33006 J33007
//! tests: J11003 platform-class-through-kotlin-expression-body
// ===== file: main/com/sun/nio/sctp/MessageInfo.java =====
// MODULE: :main ->
package com.sun.nio.sctp;

public class MessageInfo {}
// ===== file: main/api/Wrap.kt =====
// MODULE: :main ->
package api

import com.sun.nio.sctp.MessageInfo

class Wrap(val info: MessageInfo) {
    companion object {
        @JvmStatic fun identity(info: MessageInfo) = info
    }
}
// ===== file: test/Use.java =====
// MODULE: :test -> :main
import api.Wrap;
import com.sun.nio.sctp.MessageInfo;

class Use {
    int read(MessageInfo info) {
        Wrap wrapped = new Wrap(Wrap.identity(info));
        return wrapped.getInfo().bytes() + Wrap.identity(info).bytes();
    }
}
