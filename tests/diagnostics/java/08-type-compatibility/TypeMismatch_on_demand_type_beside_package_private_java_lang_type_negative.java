//! tests: J08001 on-demand-type-beside-package-private-java-lang-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0732a5e609c80289
// ===== file: lib/Terminator.java =====
package lib;

public interface Terminator {
    void stop();
}
// ===== file: lib/Holder.java =====
package lib;

public class Holder {
    public interface StringCoding {}

    public abstract static class CharacterData {
        public abstract int kind();
    }
}
// ===== file: app/ByPackage.java =====
package app;

import lib.*;

// `java.lang.Terminator` is package-private, so the implicit
// `import java.lang.*;` brings in no `Terminator` beside `lib.Terminator`.
class ByPackage implements Terminator {
    @Override
    public void stop() {}

    static Terminator up() {
        Terminator t = new ByPackage();
        return t;
    }
}
// ===== file: app/ByMemberType.java =====
package app;

import lib.Holder.*;

class ByMemberType implements StringCoding {
    StringCoding self = new ByMemberType();
}
// ===== file: app/ByStaticImport.java =====
package app;

import static lib.Holder.*;

class ByStaticImport extends CharacterData {
    @Override
    public int kind() {
        return 1;
    }

    CharacterData self = new ByStaticImport();
}
