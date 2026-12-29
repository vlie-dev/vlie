//! tests: J30002 implicit-super-call
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=c6bcdc71258dde03 compiler.warn.has.been.deprecated@24:14 compiler.warn.has.been.deprecated@39:1
// ===== file: lib/Publisher.java =====
package lib;

public abstract class Publisher {
    @Deprecated
    protected Publisher() { }

    protected Publisher(String name) { }
}
// ===== file: Uses.java =====
// A constructor that invokes no other one starts with an implicit `super()`
// (JLS 8.8.7), which uses the superclass's deprecated constructor at the
// body's `{`; `this(...)` and an explicit `super(...)` start with no
// implicit one. A class that declares no constructor has a default one
// whose `super()` uses it at the class (JLS 8.8.9).
import lib.Publisher;

class Mailer extends Publisher {
    int retries;

    Mailer() {
//           ^ J30002 implicit-super-call
        retries = 1;
    }

    Mailer(int retries) {
        this();
        this.retries = retries;
    }

    Mailer(String name) {
        super(name);
    }
}

class Notifier extends Publisher {
//~^ J30002 default-constructor
}
