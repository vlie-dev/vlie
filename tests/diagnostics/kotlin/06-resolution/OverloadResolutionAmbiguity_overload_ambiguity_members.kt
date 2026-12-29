//! verdict: kotlinc 2.4.20 reject h=0a220d0b4cb626d7 OVERLOAD_RESOLUTION_AMBIGUITY@12:9
//! tests: K06008 overload-ambiguity-members
interface Shape
interface Drawable
class Widget : Shape, Drawable

class Renderer {
    fun render(s: Shape) {}
    fun render(d: Drawable) {}

    fun run(w: Widget) {
        render(w)
     // ^^^^^^^^^ K06008
    }
}
