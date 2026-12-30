//! tests: J08020 functional-targets
//! tests: J08021 functional-targets
//! tests: J08022 functional-targets
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b546c44698ee85b5
import java.io.Serializable;
import java.util.Comparator;

class Targets {
    interface Redeclared extends Runnable {
        void run();
    }

    interface WithObjectMethods {
        void act();
        boolean equals(Object o);
        String toString();
    }

    interface Overrides extends Runnable {
        void run();
        default void stop() { }
    }

    static int compare(String a, String b) {
        return a.compareTo(b);
    }

    Redeclared redeclared = () -> { };
    WithObjectMethods withObjectMethods = () -> { };
    Overrides overrides = () -> { };
    Comparator<String> comparator = (a, b) -> 0;
    Comparator<String> reference = Targets::compare;
    Object serializable = (Runnable & Serializable) () -> { };
    Object withMarker = (Runnable & Cloneable) () -> { };
}
