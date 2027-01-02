// ===== file: q/Singletons.kt =====
package q

object Registry
data object Empty
internal object Hidden
class Widget { companion object }
class Parser { companion object Factory }
interface Codec { companion object }
class Outer { object Nested }
class Closed private constructor()

// Near misses: kotlinc gives each of these a public constructor.
class Plain
open class Open
class Defaults(val size: Int = 1)
// ===== file: p/Use.java =====
package p;

import q.*;

class Use {
    void create() {
        new Registry(); //~ J04001 kotlin-object-constructor
        new Empty(); //~ J04001 kotlin-object-constructor
        new Hidden(); //~ J04001 kotlin-object-constructor
        new Widget.Companion(); //~ J04001 kotlin-object-constructor
        new Parser.Factory(); //~ J04001 kotlin-object-constructor
        new Codec.Companion(); //~ J04001 kotlin-object-constructor
        new Outer.Nested(); //~ J04001 kotlin-object-constructor
        new Closed(); //~ J04001 kotlin-object-constructor
    }

    Object[] allowed() {
        return new Object[] {
            new Plain(), new Open(), new Open() {}, new Defaults(), new Defaults(2), new Widget(),
            Registry.INSTANCE, Widget.Companion, Parser.Factory, Codec.Companion,
            Outer.Nested.INSTANCE,
        };
    }
}
