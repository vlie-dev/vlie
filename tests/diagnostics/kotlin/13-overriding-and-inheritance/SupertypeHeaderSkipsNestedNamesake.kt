//! verdict: kotlinc 2.4.20 accept h=643a02d669e45ed4
//! expect: none
package example

interface Browser {
    fun navigateTo(url: String)
}

class WebBrowser : Browser {
    override fun navigateTo(url: String) {
        println(url)
    }

    private enum class Browser { firefox }
}
