//! release: 25
//! tests: J09010 raw-argument-of-inferred-variable-type
//! xlint: rawtypes
//! verdict: javac 25.0.5 accept h=aee36cc4f5670203 compiler.warn.raw.class.use@21:30 compiler.warn.raw.class.use@23:28 compiler.warn.raw.class.use@23:45 compiler.warn.raw.class.use@26:33 compiler.warn.raw.class.use@26:48 compiler.warn.raw.class.use@29:14 compiler.warn.raw.class.use@29:41
import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Function;

// The type javac infers for a bare lambda parameter or a `var` enhanced
// `for` variable has a raw argument, directly, nested or as a wildcard's
// bound.
class Spec<T> {
    void supplier(Function<String, T> f) {}
}

class Registry {
    <T> void register(Class<T> c, Consumer<Spec<T>> customizer) {}

    void m() {
        register(List.class, spec -> spec.supplier(s -> null));
        //~^ J09010 raw-argument-of-inferred-variable-type
        Consumer<List<List<List>>> nested = l -> {};
        //~^ J09010 raw-argument-of-inferred-variable-type
        //~^^ J09010 raw-argument-of-inferred-variable-type
        Consumer<List<? extends List>> bound = w -> {};
        //~^ J09010 raw-argument-of-inferred-variable-type
        //~^^ J09010 raw-argument-of-inferred-variable-type
        for (var x : new ArrayList<List<List>>()) {}
        //~^ J09010 raw-argument-of-inferred-variable-type
        //~^^ J09010 raw-argument-of-inferred-variable-type
    }
}
