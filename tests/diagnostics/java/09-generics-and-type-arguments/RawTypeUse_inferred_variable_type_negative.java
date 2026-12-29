//! tests: J09010 inferred-variable-type-unchecked
//! expect: none
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=64d283ff59a6fcb4
import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;

// javac leaves unchecked the inferred type itself, an outermost `Class`'s
// arguments, an array's element type, a parameterized argument, and a local
// `var`, whose type tree javac makes only after checking it.
class Inferred {
    @SuppressWarnings("rawtypes")
    static void classOfRaw(Consumer<Class<List>> c) {}

    @SuppressWarnings("rawtypes")
    static void arrayOfRaw(Consumer<List[]> c) {}

    @SuppressWarnings("rawtypes")
    static void raw(Consumer<List> c) {}

    @SuppressWarnings("rawtypes")
    static List<List> rawElements() {
        return null;
    }

    void m() {
        classOfRaw(k -> {});
        arrayOfRaw(arr -> {});
        raw(r -> {});
        Consumer<List<List<String>>> p = l -> {};
        var local = rawElements();
        for (var x : new ArrayList<List<String>>()) {}
    }
}
