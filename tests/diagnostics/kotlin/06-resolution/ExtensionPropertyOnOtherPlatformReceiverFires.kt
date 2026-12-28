//! verdict: kotlinc 2.4.20 reject h=34f9035a6e0cd2a6 UNRESOLVED_REFERENCE_WRONG_RECEIVER@6:59
import javax.swing.JScrollBar

class Sync {
    private val JScrollBar.percentValue: Float? get() = null
    private fun read(bar: JScrollBar): Float? = bar.model.percentValue
    //                                          ^^^^^^^^^^^^^^^^^^^^^^ K06011
    //                                          ^^^^^^^^^^^^^^^^^^^^^^ K46001
}
