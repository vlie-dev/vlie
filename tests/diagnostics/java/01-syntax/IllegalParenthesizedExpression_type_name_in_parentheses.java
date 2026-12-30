//! verdict: javac 27.0.1.1 reject h=c8bff2b4a6946657 compiler.err.illegal.parenthesized.expression@3:16 compiler.err.illegal.parenthesized.expression@5:15
class Parens {
    String s = (Integer).toString(123);
//             ^ J01107 type-name-in-parentheses
    int max = (java.lang.Integer).MAX_VALUE;
//            ^ J01107 type-name-in-parentheses
}
