//! from: error-prone/UPlaceholderStatement.java
//! tests: J08009 poly-switch-lambda
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bcd637341f4ded0a
import java.util.List;
import java.util.Optional;

class LambdaSwitchTarget {
    Optional<List<Number>> choose(Optional<List<Number>> prior, Optional<Integer> next) {
        return prior.or(() -> next.map((Integer x) -> switch (x) {
            case 1 -> List.of(x);
            default -> List.of(1.0);
        }));
    }
}
