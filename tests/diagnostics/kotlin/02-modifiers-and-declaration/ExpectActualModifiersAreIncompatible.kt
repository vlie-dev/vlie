//! verdict: kotlinc 2.4.20 reject h=cb761777ebf47b12 INCOMPATIBLE_MODIFIERS@2:5 NOT_A_MULTIPLATFORM_COMPILATION@2:5 INCOMPATIBLE_MODIFIERS@2:12 INCOMPATIBLE_MODIFIERS@5:5 NOT_A_MULTIPLATFORM_COMPILATION@5:5 INCOMPATIBLE_MODIFIERS@5:12 EXPECTED_CLASS_CONSTRUCTOR_PROPERTY_PARAMETER@5:30
    expect actual fun platform()
//  ^^^^^^ K02010 expect-actual
//         ^^^^^^ K02010 expect-actual
    expect data class Shared(val x: Int)
//  ^^^^^^ K02010 data-pair
//         ^^^^ K02010 data-pair
