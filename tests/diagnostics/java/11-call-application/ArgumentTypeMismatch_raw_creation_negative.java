//! tests: J11003 raw-creation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b3f6b58750202551
// ===== file: lib/Settings.java =====
package lib;

public interface Settings<T> {}
// ===== file: lib/Handler.java =====
package lib;

public class Handler<T> {
    public Handler(Settings<T> settings) {}
}
// ===== file: app/Use.java =====
package app;

import lib.Handler;
import lib.Settings;

class Use {
    static <T> T create(Settings<T> settings, Handler<T> handler) {
        return null;
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    Object run(Settings<?> settings) {
        return create(settings, new Handler(settings));
    }
}
