//! expect: none
//! verdict: javac 27.0.1.1 accept h=b11e67e04225a366
import java.util.Map.Entry.*;
import static java.util.HashMap.*;
import static java.util.Map.Entry.comparingByKey;
class Checks {
    Object c = comparingByKey();
}
