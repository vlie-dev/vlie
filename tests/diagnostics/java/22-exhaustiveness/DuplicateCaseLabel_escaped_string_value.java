//! verdict: javac 27.0.1.1 reject h=29c173578c42b790 compiler.err.duplicate.case.label@9:13 compiler.err.duplicate.case.label@14:13
// A string label's value is the characters its escapes stand for, so
// "\101" repeats "A", and "\t" repeats "\011" (JLS 3.10.7).
class Labels {
    int code(String s) {
        switch (s) {
            case "A":
                return 1;
            case "\101":
//          ^^^^^^^^^^^^ J22004 escaped-string-value
                return 2;
            case "\t":
                return 3;
            case "\011":
//          ^^^^^^^^^^^^ J22004 escaped-string-value
                return 4;
            default:
                return 0;
        }
    }
}
