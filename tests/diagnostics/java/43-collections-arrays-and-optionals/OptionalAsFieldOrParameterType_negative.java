//! tests: J43001 optional-as-return-type
//! expect: none
//! enable: J43001
//! verdict: javac 27.0.1.1 accept h=24ea304479e71d33
import java.util.Optional;
import java.util.function.Function;

interface Source<T> {
    void accept(T value);
}

interface Store<T> {
    void put(T value);
}

class OptionalAsFieldOrParameterType_negative implements Source<Optional<String>>, Store<Optional<String>> {
    private String name;

    // An Optional is meant as a return type.
    Optional<String> name() {
        return Optional.ofNullable(name);
    }

    // An override takes the parameter type of the method it overrides.
    @Override
    public void accept(Optional<String> value) {
        name = value.orElse(null);
    }

    // An array of Optional is an array.
    Optional<String>[] array;
    Optional<String> dimensions[];

    // An override without the annotation still takes its parameter type.
    public void put(Optional<String> value) {}

    void arrays(Optional<String>... varargs) {}

    void cStyle(Optional<String> xs[]) {}

    // A record component and a catch parameter aren't parameters of a method.
    record Pair(Optional<String> first) {}

    void caught() {
        try {
            name = null;
        } catch (RuntimeException e) {
        }
    }

    void locals() {
        Optional<String> local = name();
        Function<Optional<String>, String> f = o -> o.orElse("");
        f.apply(local);
    }
}
