# Third-party code

- `stb_image.h` v2.34, from https://github.com/nothings/stb (commit 6b5799bae8a1fe3792691ef4b72ae26434c3e799).
  Public domain / MIT (see the end of the file). Sant OS uses it to decode images (JPEG, PNG, BMP,
  GIF) and, through its zlib functions, to inflate the compressed files inside an EPUB.
