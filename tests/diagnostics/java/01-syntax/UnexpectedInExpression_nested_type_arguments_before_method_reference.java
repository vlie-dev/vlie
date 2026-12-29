//! tests: J01029 nested-type-arguments-before-method-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=54dc3d85ab418d6f
import java.util.function.Function;

class Box<T> {
    final T value;

    Box(T value) {
        this.value = value;
    }

    T unwrap() {
        return value;
    }

    static class Inner<U> {
        final U item;

        Inner(U item) {
            this.item = item;
        }

        U get() {
            return item;
        }
    }
}

class MethodRefNestedTypeArgs {
    Function<Box<String>, Box<Box<String>>> ctorTwo = Box<Box<String>>::new;
    Function<Box<Box<String>>, Box<Box<Box<String>>>> ctorThree = Box<Box<Box<String>>>::new;
    Function<Box<Box<?>>, Box<?>> instanceTwo = Box<Box<?>>::unwrap;
    Function<Box.Inner<Box<String>>, Box<String>> qualifiedTwo = Box.Inner<Box<String>>::get;
}
