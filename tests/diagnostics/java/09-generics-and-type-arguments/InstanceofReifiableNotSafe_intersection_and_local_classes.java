//! tests: J09020 intersection-and-local-instanceof-reifiable
//! verdict: javac 27.0.1.1 reject h=40391f245ca32f69 compiler.err.instanceof.reifiable.not.safe@13:22 compiler.err.instanceof.reifiable.not.safe@15:22

import java.io.Serializable;
import java.util.List;

class InstanceofIntersectionAndLocal {
    void checks(Object o) {
        class LocalBox<T> {}
        interface LocalIface {}
        var anon = new Object() {};

        boolean b1 = ((Runnable & Serializable) o) instanceof List<String>;
        //~^ J09020 intersection-and-local-instanceof-reifiable
        boolean b2 = o instanceof LocalBox<String>;
        //~^ J09020 intersection-and-local-instanceof-reifiable
        boolean b3 = o instanceof LocalBox<?>;
        boolean b4 = anon instanceof LocalIface;
        boolean b5 = ((Runnable & Serializable) o) instanceof LocalIface;
    }
}
