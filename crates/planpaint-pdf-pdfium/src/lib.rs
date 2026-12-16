//! PDF inspection, rendering, extraction and metadata reading through a
//! dedicated PDFium worker that exclusively owns the native library.
//! ADR 0005 permits `planpaint-application`, `planpaint-domain` and
//! `planpaint-raster` as internal production dependencies.

#[allow(unsafe_code)]
mod ffi {
    //! Only the PDFium worker may call PDFium. Native handles stay on that thread.
}
