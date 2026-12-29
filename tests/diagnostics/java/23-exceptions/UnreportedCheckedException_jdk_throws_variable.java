//! tests: J23001 jdk-throws-variable-from-a-lambda-body
//! verdict: javac 27.0.1.1 reject h=aa60b6857b955e4e compiler.err.unreported.exception.need.to.catch.or.throw@8:29
import java.io.IOException;
import java.util.Optional;

class T {
    String f(Optional<String> o) {
        return o.orElseThrow(() -> new IOException()); //~ J23001 jdk-throws-variable-from-a-lambda-body
    }
}
