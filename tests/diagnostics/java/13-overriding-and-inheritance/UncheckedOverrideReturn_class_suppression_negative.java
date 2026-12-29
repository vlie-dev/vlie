//! tests: J13018 class-suppression-or-concrete-override
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=42b734a2547bb5c0
import java.util.List;

interface Source {
    List<String> names();
}

class Concrete {
    List<String> items() { return null; }
}

@SuppressWarnings({"unchecked", "rawtypes"})
class SuppressedClass implements Source {
    public List names() { return null; }
}

class SuppressedConcreteOverride extends Concrete {
    @SuppressWarnings({"unchecked", "rawtypes"})
    List items() { return null; }
}
