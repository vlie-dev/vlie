//! tests: J07014 local-class-not-shadowed-by-private-superclass-member
//! verdict: javac 27.0.1.1 reject h=b8187731f4e436ef compiler.err.local.cant.be.inst.static(-,kindname.class)@41:17
class LocalClassShadowing {
    static class Base {
        static class L {}
    }

    static class PrivateBase {
        private static class L {}
    }

    interface IBase {
        class L {}
    }

    void run() {
        class L {}

        class LocalExtendsBase extends Base {
            static void ok() {
                new L();
            }
        }

        class LocalWithNested {
            static class Sub implements IBase {
                void ok() {
                    new L();
                }
            }
        }

        Object anon = new Base() {
            static void ok() {
                new L();
            }
        };

        class LocalExtendsPrivate extends PrivateBase {
            static void bad() {
                new L();
//~^ J07014 local-class-not-shadowed-by-private-superclass-member
            }
        }
    }
}
