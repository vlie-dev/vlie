//! tests: J43001 optional-as-return-type
//! expect: none
//! enable: J43001
//! verdict: javac 25.0.5 accept h=a09303ca1915116b
import java.util.Optional;
import java.util.function.Function;

interface Source<T> {
    void accept(T value);
}

class OptionalAsFieldOrParameterType_negative implements Source<Optional<String>> {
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

    void locals() {
        Optional<String> local = name();
        Function<Optional<String>, String> f = o -> o.orElse("");
        f.apply(local);
    }
}
