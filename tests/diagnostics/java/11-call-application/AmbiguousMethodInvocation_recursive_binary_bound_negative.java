//! tests: J11006 recursive-binary-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c99a3501f79bf6ec
// ===== file: classpath/lib/lib/Chooser.java =====
package lib;

import java.io.Serializable;
import java.util.Collection;
import java.util.List;

public class Chooser {
    public static <T extends Comparable<T> & Serializable> String pick(List<T> values) {
        return "list";
    }

    public static <T extends Comparable<T> & Serializable> Object pick(Collection<T> values) {
        return "collection";
    }
}
// ===== file: Use.java =====
import java.util.Collection;
import java.util.List;
import lib.Chooser;

class Use {
    String list(List<String> values) {
        return Chooser.pick(values);
    }

    Object collection(Collection<String> values) {
        return Chooser.pick(values);
    }
}
