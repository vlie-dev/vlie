//! verdict: javac 27.0.1.1 reject h=04df726182caf9ba compiler.err.const.expr.req@8:18 compiler.err.string.const.req@16:18
class T {
    int i = 3;
    String s = "three";
    String a(int arg) {
        switch (arg) {
            case 0: return "zero";
            case i: return "i";
//               ^ J22017 non-constant-int-label
        }
        return "";
    }
    int b(String arg) {
        switch (arg) {
            case "one": return 1;
            case s: return 3;
//               ^ J22017 non-constant-string-label
        }
        return 0;
    }
}
