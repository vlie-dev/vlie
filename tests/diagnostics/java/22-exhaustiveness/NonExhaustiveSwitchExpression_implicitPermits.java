//! verdict: javac 27.0.1.1 reject h=9fdc4aea9a843b2e compiler.err.not.exhaustive.details@10:16
sealed interface Shape {}

final class Circle implements Shape {}

final class Square implements Shape {}

class U {
    int f(Shape s) {
        return switch (s) {
//             ^^^^^^ J22001 implicit-permits-subtype-missing
            case Circle c -> 1;
        };
    }
}
