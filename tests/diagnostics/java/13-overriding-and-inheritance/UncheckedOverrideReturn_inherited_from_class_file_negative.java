//! tests: J13018 class-file-implementation-parameterized
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=1cb5f53e6db3c251
// A class-file implementation read through a parameterized superclass keeps
// its type arguments, and one read through a raw superclass whose interface
// is reached raw too compares two erased types.
import java.util.AbstractList;
import java.util.AbstractMap;
import java.util.Set;
import java.util.Map;

abstract class Strings extends AbstractList<String> {}

@SuppressWarnings("rawtypes")
abstract class RawList extends AbstractList {}

abstract class Table extends AbstractMap<String, Integer> {
    public Set<Map.Entry<String, Integer>> entrySet() { return null; }
}

abstract class SubTable extends Table {}
