//! release: 25
//! tests: J13018 method-suppression-on-abstract-override
//! xlint: unchecked
//! verdict: javac 25.0.5 accept h=72b34834f847f748 compiler.warn.override.unchecked.ret(compiler.misc.unchecked.implement,-)@17:17 compiler.warn.override.unchecked.ret(compiler.misc.unchecked.override,-)@23:10
import java.util.List;

interface Source {
    List<String> names();
}

abstract class Base {
    abstract List<String> values();
}

class FromInterface implements Source {
    @SuppressWarnings({"unchecked", "rawtypes"})
    public List names() { return null; }
    //~^ J13018 method-suppression-on-abstract-override
}

class FromAbstract extends Base {
    @SuppressWarnings({"unchecked", "rawtypes"})
    List values() { return null; }
    //~^ J13018 method-suppression-on-abstract-override
}
