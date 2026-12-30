//! tests: J11006 raw-vs-generic-supertype
//! verdict: javac 27.0.1.1 reject h=45adb6c860244d19 compiler.err.ref.ambiguous@15:9 compiler.err.ref.ambiguous@17:9
import java.util.ArrayList;
import java.util.Collection;

@SuppressWarnings("rawtypes")
class Calls {
    static void pick(ArrayList a) {}

    static <T> void pick(Collection<T> c) {}

    // Condition: a raw-parameter overload and a generic-supertype overload are
    // mutually incomparable under JLS 18.5.4 strict subtyping.
    void run(ArrayList<String> typed, ArrayList raw) {
        pick(typed);
//      ^^^^^^^^^^^ J11006 raw-vs-generic-supertype
        pick(raw);
//      ^^^^^^^^^ J11006 raw-vs-generic-supertype
    }
}
