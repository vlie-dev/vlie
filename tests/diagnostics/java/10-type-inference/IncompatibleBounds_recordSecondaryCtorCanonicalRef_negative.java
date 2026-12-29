//! tests: J10002 record-secondary-ctor-canonical-ref
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2281f8f1a6b67ae7
import java.util.List;
import java.util.stream.Collectors;
class RecordSecondaryCtor {
    public record Result(String content) {
        public Result(int code) {
            this(Integer.toString(code));
        }
    }
    List<Result> wrap(List<String> items) {
        return items.stream().map(Result::new).collect(Collectors.toList());
    }
}
