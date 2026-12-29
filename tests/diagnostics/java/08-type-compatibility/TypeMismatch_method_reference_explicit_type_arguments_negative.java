//! tests: J08001 method-reference-explicit-type-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c6497afaa99b9823
import java.util.List;
import java.util.stream.Collectors;

interface Decoder {}

class Registered {
    public <T extends Decoder> T getInstance() {
        return null;
    }
}

class Probe<T extends Decoder> {
    List<T> decoders;

    Probe(List<Registered> registered) {
        decoders = registered.stream()
            .map(Registered::<T>getInstance)
            .collect(Collectors.toList());
    }
}
