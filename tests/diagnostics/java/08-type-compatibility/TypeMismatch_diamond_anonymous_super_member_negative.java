//! tests: J08001 diamond-anonymous-super-member
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f47373aa67da222b
import java.util.ArrayList;
import java.util.List;
import java.util.stream.Stream;

class Uses {
    // Condition: an anonymous class whose creation writes a diamond infers
    // its supertype's arguments (JLS 15.9.3), so `super.stream()` is a
    // `Stream<String>`, never a raw `Stream`.
    List<String> input = new ArrayList<>(List.of("foo", "bar")) {
        @Override
        public Stream<String> stream() {
            return super.stream().onClose(() -> {});
        }
    };
}
