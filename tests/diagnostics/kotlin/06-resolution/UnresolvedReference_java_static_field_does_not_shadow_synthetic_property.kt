//! tests: K06004 java-static-field-does-not-shadow-synthetic-property
//! verdict: kotlinc 2.4.20 reject h=9f982649dbf14bd8 INITIALIZER_TYPE_MISMATCH@31:26 INITIALIZER_TYPE_MISMATCH@33:30 INITIALIZER_TYPE_MISMATCH@35:27 INITIALIZER_TYPE_MISMATCH@37:28
// ===== file: p/Swatch.java =====
package p;

public class Swatch {
    public static final Swatch red = new Swatch();
    public int getRed() { return 0; }
    public Swatch tone = new Swatch();
    public int getTone() { return 0; }
}
// ===== file: q/Use.kt =====
package q

import java.awt.Color
import p.Swatch

// A Java static field is not a member of an instance receiver, so reading
// `red` through an explicit or implicit instance receiver reads `getRed()`.
fun Color.blend(background: Color, alpha: Float): Float =
    (1 - alpha) * background.red + alpha * red

fun Swatch.readExplicitAndImplicit(other: Swatch): Int = other.red + red

fun Swatch.readInLambda(other: Swatch): Int = other.run { red }

// Near misses: a static qualifier reads the static field, an instance read
// has the getter's type rather than the static field's, and a real instance
// field still shadows a synthetic property.
fun nearMisses(color: Color, swatch: Swatch) {
    val staticColor: Int = Color.red
//                         ^^^^^^^^^ K08001
    val instanceColor: Color = color.red
//                             ^^^^^^^^^ K08001
    val staticSwatch: Int = Swatch.red
//                          ^^^^^^^^^^ K08001
    val instanceField: Int = swatch.tone
//                           ^^^^^^^^^^^ K08001
}
