//! tests: J31009 non-serializable-field-type
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=a19b3081672bc045 compiler.warn.non.serializable.instance.field@16:12 compiler.warn.non.serializable.instance.field@18:11 compiler.warn.non.serializable.instance.field@20:15 compiler.warn.non.serializable.instance.field@22:18 compiler.warn.non.serializable.instance.field@24:7 compiler.warn.non.serializable.instance.field.array@26:19 compiler.warn.non.serializable.instance.field@28:15 compiler.warn.non.serializable.instance.field@28:22 compiler.warn.non.serializable.instance.field@39:15 compiler.warn.non.serializable.instance.field@45:15
import java.io.Externalizable;
import java.io.ObjectInput;
import java.io.ObjectOutput;
import java.io.Serializable;
import java.util.List;

interface Plain {}

class NotSerial {}

class Holder<T> implements Serializable {
    private static final long serialVersionUID = 1L;
    Object anything;
    //~^ J31009 non-serializable-field-type
    Plain plain;
    //~^ J31009 non-serializable-field-type
    NotSerial notSerial;
    //~^ J31009 non-serializable-field-type
    List<String> names;
    //~^ J31009 non-serializable-field-type
    T value;
    //~^ J31009 non-serializable-field-type
    NotSerial[][] grid;
    //~^ J31009 non-serializable-field-type
    NotSerial first, second;
    //~^ J31009 non-serializable-field-type
    //~^^ J31009 non-serializable-field-type
}

class Base implements Serializable {
    private static final long serialVersionUID = 1L;
}

class Derived extends Base {
    private static final long serialVersionUID = 1L;
    NotSerial inherited;
    //~^ J31009 non-serializable-field-type
}

class External implements Externalizable {
    private static final long serialVersionUID = 1L;
    NotSerial external;
    //~^ J31009 non-serializable-field-type

    public External() {}

    public void writeExternal(ObjectOutput out) {}

    public void readExternal(ObjectInput in) {}
}
