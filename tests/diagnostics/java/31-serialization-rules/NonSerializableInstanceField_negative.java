//! tests: J31009 serializable-skipped-or-exempt-field
//! expect: none
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=5e9bc2fc24edfe95
import java.io.ObjectStreamField;
import java.io.Serializable;
import java.util.ArrayList;

interface Marker extends Serializable {}

class NotSerial {}

class Fields<U extends Serializable> implements Serializable {
    private static final long serialVersionUID = 1L;
    String text;
    Marker marker;
    ArrayList<String> list;
    U bounded;
    int count;
    int[] counts;
    transient NotSerial skipped;
    static NotSerial shared;

    @SuppressWarnings("serial")
    NotSerial suppressed;
}

class Persistent implements Serializable {
    private static final long serialVersionUID = 1L;
    private static final ObjectStreamField[] serialPersistentFields = {};
    NotSerial chosen;
}

record Point(NotSerial x) implements Serializable {}

enum Kind {
    ONE;
    NotSerial attached;
}

class Unserialized {
    NotSerial plain;
}
