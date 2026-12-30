//! release: 17
//! tests: J27014 unconditional-instanceof-pattern-below-release-21
//! verdict: javac 27.0.1.1 reject h=cca28b4c9b222c5b compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.unconditional.patterns.in.instanceof,-)@9:18
import java.util.ArrayList;
import java.util.List;

class Patterns {
    int length(String text) {
        if (text instanceof String same) {
//               ^^^^^^^^^^ J27014 unconditional-instanceof-pattern-below-release-21
            return same.length();
        }
        return 0;
    }

    int size(ArrayList<String> items) {
        if (items instanceof List<String> list) {
            return list.size();
        }
        return 0;
    }

    int narrow(Object value) {
        if (value instanceof String text) {
            return text.length();
        }
        return 0;
    }
}
