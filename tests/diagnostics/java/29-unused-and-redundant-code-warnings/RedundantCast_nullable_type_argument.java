//! tests: J29002 nullness-annotated-type-argument
//! xlint: cast
//! verdict: javac 27.0.1.1 accept h=c5779bb5729393f1 compiler.warn.redundant.cast@22:30
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.function.Supplier;

// A cast to the type its operand has, whose explicit type argument carries
// a type-use annotation that marks nullness, which names the same type, as
// guava's `OptionalTest` writes it; a wildcard target isn't redundant, and
// a cast whose own type carries a type annotation is never reported, as
// javac's `ignoreAnnotatedCasts` passes over it.
@Target(ElementType.TYPE_USE)
@interface Nullable {}

class Suppliers {
    static <T> Supplier<T> ofInstance(T t) {
        return null;
    }

    void m() {
        Supplier<Object> a = (Supplier<Object>) Suppliers.<@Nullable Object>ofInstance(null);
        //~^ J29002 nullness-annotated-type-argument
        Supplier<? extends Object> c = (Supplier<? extends Object>) Suppliers.<Object>ofInstance(null);
        Supplier<Object> d = (Supplier<@Nullable Object>) Suppliers.<Object>ofInstance(null);
        Supplier<Object> e = (@Nullable Supplier<Object>) Suppliers.<@Nullable Object>ofInstance(null);
    }
}
