//! tests: J11006 null-is-no-primitive-in-varargs-phase
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9024a16f56270037
interface Introspection<T> {
    T instantiate();

    default T instantiate(Object... arguments) {
        return instantiate(true, arguments);
    }

    T instantiate(boolean strictNullable, Object... arguments);
}

// Condition: `null` converts to no primitive type (JLS 5.3), so
// `instantiate(null, "John")` applies only to `instantiate(Object...)`, and
// `instantiate(boolean, Object...)` never competes with it.
class Use {
    String make(Introspection<String> introspection) {
        return introspection.instantiate(null, "John");
    }
}
