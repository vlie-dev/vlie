//! tests: J31013 inner-member-superclass
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=6ad6223e1e1e97f6 compiler.warn.serializable.missing.access.no.arg.ctor@13:5 compiler.warn.serializable.missing.access.no.arg.ctor@18:5
import java.io.Serializable;

class Outer {
    class Inner {
        public Inner() {}
    }

    class Implicit {}

    class FromInner extends Inner implements Serializable {
//  ^ J31013 inner-member-superclass
        private static final long serialVersionUID = 1L;
    }

    class FromImplicit extends Implicit implements Serializable {
//  ^ J31013 inner-member-superclass
        private static final long serialVersionUID = 1L;
    }
}
