//! tests: J09010 method-reference-searches-raw-type
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=be24aa9f432689d5 compiler.warn.raw.class.use@19:14 compiler.warn.raw.class.use@19:36 compiler.warn.raw.class.use@25:26 compiler.warn.raw.class.use@27:29
import java.util.List;
import java.util.Optional;
import java.util.function.Function;

class Base<T> {
    boolean isEmpty() {
        return true;
    }
}

class Derived<T> extends Base<T> {}

class Refs {
    // Condition: the function type's first parameter is raw, so the
    // reference searches the raw type for its instance method.
    Function<List, Integer> size = List::size;
//           ^^^^ J09010 generic-type-named-without-arguments
//                                 ^^^^ J09010 method-reference-searches-raw-type

    // Condition: the receiver reaches the qualifier's class through a raw
    // type.
    boolean run(Optional<Derived> found) {
//                       ^^^^^^^ J09010 generic-type-named-without-arguments
        return found.filter(Base::isEmpty).isPresent();
//                          ^^^^ J09010 method-reference-searches-raw-type
    }
}
