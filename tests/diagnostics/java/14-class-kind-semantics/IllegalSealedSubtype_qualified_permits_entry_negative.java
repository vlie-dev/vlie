//! tests: J14016 qualified-permits-entry-names-a-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d6df7e608120084d
class Recipes {
    sealed interface Ingredient permits Ingredient.Item {
        sealed interface Item extends Ingredient permits Ingredient.ById, Ingredient.ByTag {}

        non-sealed abstract class ById implements Item {}

        final class ByTag implements Item {}
    }
}
