//! tests: J30001 after-a-noinspection-comment
//! verdict: javac 27.0.1.1 accept h=94c4f74958a73f79 compiler.warn.has.been.deprecated.for.removal@32:9 compiler.warn.has.been.deprecated.for.removal@32:35 compiler.warn.has.been.deprecated.for.removal@36:39 compiler.warn.has.been.deprecated.for.removal@39:24
@Deprecated(forRemoval = true)
class ShutdownMonitor {
    static ShutdownMonitor getConfiguredInstance() {
        return null;
    }
}

class CookieConfig {
    @Deprecated(forRemoval = true)
    String getComment() {
        return null;
    }

    CookieConfig self() {
        return this;
    }
}

@Deprecated(forRemoval = true)
class ReadLineInputStream extends java.io.InputStream {
    @Override
    public int read() {
        return -1;
    }
}

class Server {
    Object start(CookieConfig config, java.io.InputStream in) {
        //noinspection removal
        ShutdownMonitor monitor = ShutdownMonitor.getConfiguredInstance();
        //~^ J30001 after-a-noinspection-comment
        //~^^ J30001 after-a-noinspection-comment
        // noinspection removal
        String comment = config.self().getComment();
        //~^ J30001 after-a-noinspection-comment
        //noinspection removal
        Object line = (ReadLineInputStream) in;
        //~^ J30001 after-a-noinspection-comment
        return monitor + comment + line;
    }
}
