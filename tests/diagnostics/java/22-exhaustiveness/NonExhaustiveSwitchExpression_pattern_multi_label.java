//! tests: J22001 exhaustive-multi-label-patterns
//! verdict: javac 27.0.1.1 reject h=2c8ae656f0907f71 compiler.err.not.exhaustive.details@9:16
sealed interface S permits A, B, C {}
final class A implements S {}
final class B implements S {}
final class C implements S {}
class T {
    int incomplete(S s) {
        return switch (s) {
//             ^^^^^^ J22001 multi-label-patterns-missing-subtype
            case A _, B _ -> 1;
        };
    }

    int exhaustive(S s) {
        return switch (s) {
            case A _, B _, C _ -> 1;
        };
    }
}
