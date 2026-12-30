//! verdict: javac 27.0.1.1 reject h=d85480df2157e59a compiler.err.duplicate.case.label@9:13
class Labels {
    int code(String input) {
        final String prefix = (String) "ab";
        final String label = !false ? prefix + "cd" + "ef" + "gh" : "other";
        switch (input) {
            case label:
                return 1;
            case "abcdefgh":
//          ^^^^^^^^^^^^^^^ J22004 conditional-local-concatenation
                return 2;
            default:
                return 0;
        }
    }
}
