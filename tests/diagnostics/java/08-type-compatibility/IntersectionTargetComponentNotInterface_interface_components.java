//! tests: J08025 interface-components
//! expect: none
//! verdict: javac 25.0.5 accept h=60a6152845af66d0
import java.io.Serializable;

class IntersectionTargetComponentNotInterfaceValid {
    Runnable r = (Object & Runnable & Serializable) () -> {};
}
