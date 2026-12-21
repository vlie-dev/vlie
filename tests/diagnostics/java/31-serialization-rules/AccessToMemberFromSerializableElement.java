//! tests: J31016 package-private-field-in-anonymous-class
//! options: -XDwarnOnAccessToMembers
//! verdict: javac 25.0.5 accept h=35eb4004dc9584a5 compiler.warn.access.to.member.from.serializable.element@10:17
import java.io.Serializable;
class WarnSerializableLambda {
    private void m1() {
        new SerializableClass() {
            @Override
            public void m() {
                packageField = "";
//~^ J31016 package-private-field-in-anonymous-class
            }
        };
    }
    String packageField;
    class SerializableClass implements Serializable {
        public void m() {}
    }
}
