//! release: 15
//! tests: J27014 non-reifiable-instanceof-below-release-16
//! verdict: javac 27.0.1.1 reject h=d7c93d8b8de05b59 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.reifiable.types.instanceof,-)@10:29
import java.util.List;

class Tests {
    @SuppressWarnings("rawtypes")
    List items;

    boolean strings = items instanceof List<String>;
//                          ^^^^^^^^^^ J27014 non-reifiable-instanceof-below-release-16
}
