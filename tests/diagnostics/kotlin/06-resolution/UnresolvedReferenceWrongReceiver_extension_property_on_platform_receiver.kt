//! tests: K06011 extension-property-on-platform-receiver
//! verdict: kotlinc 2.4.20 accept h=bca838b032d0b186
import javax.swing.BoundedRangeModel
import javax.swing.JScrollBar

class Sync {
    private val BoundedRangeModel.percentValue: Float? get() = null
    private var JScrollBar.percentValue: Float?
        get() = model.percentValue //~ K46001
        set(value) {}
}
