//! tests: J11003 inherited-member-type-by-type-import-on-demand
//! verdict: javac 27.0.1.1 reject h=e206fc4d59726dda compiler.err.cant.resolve(-,kindname.class)@28:38 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@31:24
// ===== file: lib/Base.java =====
package lib;

public class Base {
    public interface Nested {}
}
// ===== file: lib/Sub.java =====
package lib;

public class Sub extends Base {}
// ===== file: lib/Consumer.java =====
package lib;

public interface Consumer<T> {
    void accept(T t);
}
// ===== file: app/Use.java =====
package app;

import lib.Consumer;
import lib.Sub.*;

// `import lib.Sub.*;` brings in only the member types `Sub` declares, never
// the `Nested` it inherits (JLS 7.5.2), so `Nested` names no type here and
// `Take` is a `Consumer` of an unknown type, reported only where it's written.
final class Take implements Consumer<Nested> {
    //~^ J06007
    @Override
    public void accept(Nested n) {}
    //~^ J06007
}

class Use {
    static void accept(Consumer<? super String> c) {}

    static void run() {
        accept(new Take());
    }
}
