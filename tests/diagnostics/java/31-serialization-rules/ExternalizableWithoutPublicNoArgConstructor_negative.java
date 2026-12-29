//! tests: J31014 public-no-arg-constructor
//! expect: none
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=a102aebe03523ccc
import java.io.*;
public class ExternalizableWithoutPublicNoArgConstructor_negative implements Externalizable {
    private static final long serialVersionUID = 42;
    public ExternalizableWithoutPublicNoArgConstructor_negative() { }
    public ExternalizableWithoutPublicNoArgConstructor_negative(int foo) { }
    public void writeExternal(ObjectOutput out) throws IOException { }
    public void readExternal(ObjectInput in) throws IOException, ClassNotFoundException { }
}
