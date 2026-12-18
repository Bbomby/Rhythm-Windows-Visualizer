// SPDX-License-Identifier: GPL-3.0-or-later
package android.graphics

/** JVM stand-in: a bitmap as ARGB ints, enough for shared code that only reads pixels (Palette). */
class Bitmap private constructor(val width: Int, val height: Int, private val argb: IntArray) {
    enum class Config { ARGB_8888 }

    val config: Config get() = Config.ARGB_8888

    fun getPixel(x: Int, y: Int): Int = argb[y * width + x]

    fun getPixels(out: IntArray, offset: Int, stride: Int, x: Int, y: Int, w: Int, h: Int) {
        for (r in 0 until h) System.arraycopy(argb, (y + r) * width + x, out, offset + r * stride, w)
    }

    companion object {
        /** From RGBA bytes, top row first (what the desktop's cover art loader gives). */
        fun fromRgba(rgba: ByteArray, width: Int, height: Int): Bitmap {
            require(rgba.size >= width * height * 4)
            val px = IntArray(width * height) { i ->
                val o = i * 4
                ((rgba[o + 3].toInt() and 0xff) shl 24) or ((rgba[o].toInt() and 0xff) shl 16) or
                    ((rgba[o + 1].toInt() and 0xff) shl 8) or (rgba[o + 2].toInt() and 0xff)
            }
            return Bitmap(width, height, px)
        }

        /** Nearest-neighbour scaling (the filter flag is ignored). */
        fun createScaledBitmap(src: Bitmap, w: Int, h: Int, @Suppress("UNUSED_PARAMETER") filter: Boolean): Bitmap {
            val px = IntArray(w * h) { i -> src.argb[(i / w) * src.height / h * src.width + (i % w) * src.width / w] }
            return Bitmap(w, h, px)
        }
    }
}
