//! tests: J13016 superclass-hash-code-or-comparator
//! expect: none
//! xlint: overrides
//! verdict: javac 27.0.1.1 accept h=2281333712a596ae
import java.util.AbstractList;
import java.util.Comparator;

// The `hashCode()` a class has comes from a superclass below `Object`, a
// source one, an abstract one and a class-file one, or the class is an
// anonymous `Comparator`, which javac exempts, or its `equals` takes no
// `Object`.
class WithHash {
    public int hashCode() {
        return 1;
    }
}

class UnderWithHash extends WithHash {
    public boolean equals(Object o) {
        return true;
    }
}

abstract class AbstractHash {
    public abstract int hashCode();
}

class UnderAbstractHash extends AbstractHash {
    public int hashCode() {
        return 2;
    }

    public boolean equals(Object o) {
        return true;
    }
}

abstract class UnderAbstractList extends AbstractList<String> {}

class UnderClassFileHash extends UnderAbstractList {
    public String get(int i) {
        return "";
    }

    public int size() {
        return 0;
    }

    public boolean equals(Object o) {
        return true;
    }
}

class Others {
    Comparator<String> c = new Comparator<String>() {
        public int compare(String a, String b) {
            return 0;
        }

        public boolean equals(Object a) {
            return true;
        }
    };

    Object typed = new Object() {
        public boolean equals(String s) {
            return true;
        }
    };
}
