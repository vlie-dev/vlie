//! tests: J11006 enclosing-binary-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8c616156c9ad65b3
// ===== file: classpath/lib/lib/Box.java =====
package lib;

import java.util.Collection;
import java.util.List;

public class Box<E extends Comparable<E>> {
    public <T extends Collection<E>> String put(List<T> values) {
        return "list";
    }

    public <T extends Collection<E>> Object put(Collection<T> values) {
        return "collection";
    }

    public E value() {
        return null;
    }
}
// ===== file: Use.java =====
import java.util.List;
import java.util.Set;
import lib.Box;

class Use {
    String list(Box<String> box, List<Set<String>> values) {
        return box.put(values);
    }

    Comparable<?> value(Box<?> box) {
        return box.value();
    }

    int compare(Box<?> box) {
        return box.value().compareTo(null);
    }
}
