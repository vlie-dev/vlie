//! verdict: kotlinc 2.4.20 reject h=bb979746803df6e6 INCOMPATIBLE_MODIFIERS@2:23 INCOMPATIBLE_MODIFIERS@2:26 REPEATED_MODIFIER@2:30 INCOMPATIBLE_MODIFIERS@7:5 REPEATED_MODIFIER@7:12 INCOMPATIBLE_MODIFIERS@7:19 INCOMPATIBLE_MODIFIERS@11:5 INCOMPATIBLE_MODIFIERS@11:11 INCOMPATIBLE_MODIFIERS@11:16
interface Alternating<in out in T>
//                    ^^ K02010 one-error-per-modifier
//                       ^^^ K02010 one-error-per-modifier
//                           ^^ K02009 repeated-before-incompatible
class Holder {
    public public private fun f() {}
//  ^^^^^^ K02010 one-error-per-modifier
//         ^^^^^^ K02009 repeated-modifier
//                ^^^^^^^ K02010 one-error-per-modifier
    final open open class Nested
//  ^^^^^ K02010 one-error-per-modifier
//        ^^^^ K02010 one-error-per-modifier
//             ^^^^ K02010 incompatible-before-repeated
}
