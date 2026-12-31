//! verdict: javac 27.0.1.1 reject h=921c6d8c64a6209e compiler.err.unreported.exception.need.to.catch.or.throw@6:9 compiler.err.unreported.exception.need.to.catch.or.throw@16:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@27:36 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@34:18
import java.io.IOException;

class TypeVariableAndLocalCatch {
    <E extends Exception> void throwsTypeVar() throws E {
        throw new IOException(); //~ J23001
    }

    static void localCatch(boolean flag) {
        class LocalEx extends Exception {}
        try {
            if (flag) {
                LocalEx ex = null;
                throw ex;
            }
            throw new IOException(); //~ J23001
        } catch (LocalEx e) {}
    }

    void throwIo() throws IOException {}

    void throwsShadowsLocalClass() throws IOException {
        class IOException extends RuntimeException {}
        throw new java.io.IOException();
    }

    void throwsUnresolved() throws UnknownEx { //~ J06007
        throw new IOException();
    }

    void catchUnresolved() {
        try {
            throwIo();
        } catch (UnknownEx e) {} //~ J06007
    }
}
