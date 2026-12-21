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
