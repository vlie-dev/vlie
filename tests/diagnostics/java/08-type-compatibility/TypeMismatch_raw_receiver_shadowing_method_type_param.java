//! tests: J08001 raw-receiver-shadowing-method-type-param
//! verdict: javac 27.0.1.1 reject h=08e526c898fa5ad8 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@109:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@114:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@131:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@136:25
// JLS 4.8, 6.4.1: a generic instance method reached through a raw type takes
// the erasure of its declared return type using the method's own type
// parameters, which shadow the declaring class's of the same name — for both
// source and classpath declarations.
// ===== file: classpath/lib/lib/LibEPR.java =====
package lib;

public abstract class LibEPR {}
// ===== file: classpath/lib/lib/LibE1.java =====
package lib;

public class LibE1<T> {
    public <T extends LibEPR> T get(Class<T> clazz) {
        return null;
    }
}
// ===== file: classpath/lib/lib/LibE2.java =====
package lib;

public class LibE2<T> {
    public <U extends LibEPR> U get(Class<U> clazz) {
        return null;
    }
}
// ===== file: classpath/lib/lib/LibE3.java =====
package lib;

public class LibE3 {
    public <T extends LibEPR> T get(Class<T> clazz) {
        return null;
    }
}
// ===== file: classpath/lib/lib/LibE4.java =====
package lib;

public class LibE4<T extends LibEPR> {
    public <T> T get(Class<T> clazz) {
        return null;
    }
}
// ===== file: Proxy.java =====
package p;

import lib.LibE1;
import lib.LibE2;
import lib.LibE3;
import lib.LibE4;
import lib.LibEPR;

abstract class EPR {}

class E1<T> {
    public <T extends EPR> T get(Class<T> clazz) {
        return null;
    }
}

class E2<T> {
    public <U extends EPR> U get(Class<U> clazz) {
        return null;
    }
}

class E3 {
    public <T extends EPR> T get(Class<T> clazz) {
        return null;
    }
}

class E4<T extends EPR> {
    public <T> T get(Class<T> clazz) {
        return null;
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Sub extends E1 {
    EPR s(Class c) {
        return get(c);
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
abstract class Proxy {
    E1 e1;
    E2 e2;
    E3 e3;
    E4 e4;
    LibE1 libE1;
    LibE2 libE2;
    LibE3 libE3;
    LibE4 libE4;

    EPR a(Class c) {
        return e1.get(c);
    }

    EPR b(Class c) {
        return e2.get(c);
    }

    EPR c(Class c) {
        return e3.get(c);
    }

    EPR shadowedToObject(Class c) {
        return e4.get(c);
        //     ^ J08001 raw-receiver-shadowing-method-type-param
    }

    String exactSourceErasure(Class c) {
        return e1.get(c);
        //     ^ J08001 raw-receiver-shadowing-method-type-param
    }

    LibEPR la(Class c) {
        return libE1.get(c);
    }

    LibEPR lb(Class c) {
        return libE2.get(c);
    }

    LibEPR lc(Class c) {
        return libE3.get(c);
    }

    LibEPR libShadowedToObject(Class c) {
        return libE4.get(c);
        //     ^ J08001 raw-receiver-shadowing-method-type-param
    }

    String exactBytecodeErasure(Class c) {
        return libE1.get(c);
        //     ^ J08001 raw-receiver-shadowing-method-type-param
    }
}
