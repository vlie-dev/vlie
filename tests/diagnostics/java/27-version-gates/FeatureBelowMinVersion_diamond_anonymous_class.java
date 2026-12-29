//! release: 8
//! compilation: J33005 J33006 J33007
//! tests: J27014 diamond-on-anonymous-class-below-release-9
//! verdict: javac 27.0.1.1 reject h=ab2e50f64cb135bc compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.cant.apply.diamond.1(compiler.misc.feature.not.supported.in.source,-)@9:30
import java.util.Comparator;

class Sorting {
    Comparator<String> byLength() {
        return new Comparator<>() {
//                           ^^ J27014 diamond-on-anonymous-class-below-release-9
            public int compare(String a, String b) {
                return a.length() - b.length();
            }
        };
    }
}
