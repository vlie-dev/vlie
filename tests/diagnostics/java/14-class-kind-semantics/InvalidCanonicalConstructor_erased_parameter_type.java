//! verdict: javac 27.0.1.1 reject h=985eb2e2dcc4c317 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@6:23
import java.util.List;

@SuppressWarnings({"unchecked", "rawtypes"})
record Names(List<String> names) {
    public Names(List names) {
//~^ J14012 parameter-type-erases-to-component-type
        this.names = names;
    }
}
