//! tests: J23001 jdk-throws-variable-unchecked-or-handled
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a3bcafe295d6ee86
import java.io.IOException;
import java.util.Optional;

class T {
    String unchecked(Optional<String> o) {
        return o.orElseThrow(IllegalStateException::new);
    }

    String declared(Optional<String> o) throws IOException {
        return o.orElseThrow(IOException::new);
    }
}
