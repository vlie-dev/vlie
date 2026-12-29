//! tests: J31013 no-private-no-arg-constructor
//! expect: none
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=2320c092ec68f6a4
// ===== file: Bases.java =====
package a;

public class Bases {
    public static class OnlyArgs {
        protected OnlyArgs(int x) {}
    }

    public static class PackageNoArg {
        PackageNoArg() {}

        protected PackageNoArg(int x) {}
    }
}
// ===== file: Subs.java =====
package b;

import a.Bases;
import java.io.Serializable;

class Subs {
    static class WithArgs extends Bases.OnlyArgs implements Serializable {
        private static final long serialVersionUID = 1L;

        WithArgs() {
            super(1);
        }
    }

    static class OtherPackage extends Bases.PackageNoArg implements Serializable {
        private static final long serialVersionUID = 1L;

        OtherPackage() {
            super(1);
        }
    }
}
