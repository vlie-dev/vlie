//! xlint: serial
//! verdict: javac 25.0.5 accept h=d134861d6a6fe5ce compiler.warn.constant.SVUID@5:31
import java.io.Serializable;
class T implements Serializable {
    private static final long serialVersionUID = Integer.parseInt("0");
//                            ^^^^^^^^^^^^^^^^ J31002 non-constant-initializer
}
