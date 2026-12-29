// ===== file: p/Marker.kt =====
package p

annotation class Marker
// ===== file: p/Outer.kt =====
package p

// The members of a class are not in scope in its annotations.
@Marker
class Outer {
    @Marker val own = 1

    annotation class Marker
}
