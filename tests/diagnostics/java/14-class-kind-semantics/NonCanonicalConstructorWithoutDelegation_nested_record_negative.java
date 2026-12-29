//! tests: J14026 nested-record-components
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5f273161c69d7570
// A record's components are the ones its own header declares, not a record
// nested in its body, so `Result(Path, List<Failure>)` is the canonical
// constructor of `Result` beside a nested `Failure(Path, String)`, and needs
// no `this(...)` (JLS 8.10.4, REQ-6875). junit's `DefaultDeletionResult` is
// the shape.
import java.nio.file.Path;
import java.util.List;

record Result(Path rootDir, List<Result.Failure> failures) {
    Result(Path rootDir, List<Result.Failure> failures) {
        this.rootDir = rootDir;
        this.failures = List.copyOf(failures);
    }

    record Failure(Path path, String cause) {}
}
