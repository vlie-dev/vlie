//! tests: J13008 anonymous-and-constant-bodies-implemented
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3e0012805243df78
import java.util.AbstractList;
import java.util.Comparator;
import java.util.List;

interface Greeter {
    void greet(String who);

    default void wave() { }
}

interface Waver {
    void wave();
}

interface Named {
    String name();
}

record Person(String name) implements Named { }

class Plain {
    public void greet(String who) { }
}

class Inherits extends Plain implements Greeter { }

enum Operation {
    PLUS {
        int apply(int a) {
            return a;
        }
    },
    MINUS {
        int apply(int a) {
            return -a;
        }
    };

    abstract int apply(int a);
}

class Uses {
    abstract static class Base<T> {
        abstract void take(T t);
    }

    void m() {
        Base<String> base = new Base<String>() {
            void take(String s) { }
        };
        Comparator<String> diamond = new Comparator<>() {
            public int compare(String a, String b) {
                return 0;
            }
        };
        List<String> list = new AbstractList<String>() {
            public String get(int i) {
                return "";
            }

            public int size() {
                return 0;
            }
        };
        Greeter greeter = new Greeter() {
            public void greet(String who) { }
        };
        class Task implements Runnable {
            public void run() { }
        }
    }
}
