//! tests: J09012 unchecked-intersection-cast
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=2a42679e0dc2c328 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@10:47

import java.io.Serializable;
import java.util.List;

class UncheckedIntersectionCasts {
    void castToIntersection(Object o) {
        var x = (Serializable & List<String>) o;
        //~^ J09012 unchecked-intersection-cast
    }

    void checkedIntersectionAndLocal(Object o) {
        class LocalOpen {}
        interface LocalIface {}
        var anon = new Object() {};
        LocalIface c1 = (LocalIface) (LocalOpen) o;
        LocalIface c2 = (LocalIface) anon;
        var y = (Runnable & Serializable) o;
    }
}
