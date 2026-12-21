//! verdict: javac 25.0.5 reject h=b9dad8aef2993dac compiler.err.not.exhaustive.statement@3:28
sealed interface Expr permits Lit, Add {} final class Lit implements Expr {} final class Add implements Expr {}
class T { void h(Expr e) { switch (e) { case Lit l -> {} } } }
                        // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22002 sealed-subtype-missing
