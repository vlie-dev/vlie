//! tests: J30002 local-class-constructor
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=9291c5f467342904 compiler.warn.has.been.deprecated@23:9 compiler.warn.has.been.deprecated@27:24 compiler.warn.has.been.deprecated@37:13
// ===== file: lib/Publisher.java =====
package lib;

public abstract class Publisher {
    @Deprecated
    protected Publisher() { }

    protected Publisher(String name) { }
}
// ===== file: Uses.java =====
// A local class's constructor calls its superclass's constructor as a member
// class's does: a default constructor's `super()` at the class's `class`
// keyword, a constructor's implicit `super()` at its body's `{` (JLS 8.8.7,
// 8.8.9). A local class in a lambda body is no different. An explicit
// `super(name)` uses the constructor that isn't deprecated.
import lib.Publisher;

class Uses {
    void m() {
        class Mailer extends Publisher {
//      ^ J30002 local-class-constructor
        }
        class Notifier extends Publisher {
            Notifier() {
//                     ^ J30002 local-class-constructor
            }
        }
        class Named extends Publisher {
            Named() {
                super("n");
            }
        }
        Runnable r = () -> {
            class Pager extends Publisher {
//          ^ J30002 local-class-constructor
            }
        };
    }
}
