//! tests: J31016 no-option
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9dae1ef5dfdc51b9
import java.io.Serializable;
class WarnSerializableLambda {
    private void m1() {
        new SerializableClass() {
            @Override
            public void m() {
                packageField = "";
            }
        };
    }
    String packageField;
    class SerializableClass implements Serializable {
        public void m() {}
    }
}
