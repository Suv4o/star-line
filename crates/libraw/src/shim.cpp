// The few things we ask of LibRaw, with C types that Rust can call. The structs are repeated in lib.rs.
//
// Serial numbers and locations stay behind here: nothing in this file passes them on.

#include <cstdint>
#include <cstring>
#include <new>

#include "libraw/libraw.h"

namespace {

template <size_t N> void copy_text(char (&to)[N], const char *from) {
  std::strncpy(to, from, N - 1);
  to[N - 1] = 0;
}

// A DNG brings its own matrices, often one for lamplight and one for daylight. For other files LibRaw
// has a table of cameras. A camera that isn't in it gets a matrix of zeros.
const float (*daylight_matrix(const libraw_data_t &file))[3] {
  const unsigned d65 = 21;
  const libraw_dng_color_t(&own)[2] = file.color.dng_color;
  // The green row's middle number is always well above zero in a real matrix.
  auto given = [&](int i) { return own[i].colormatrix[1][1] != 0; };
  if (file.idata.dng_version) {
    if (given(0) && (own[0].illuminant == d65 || !given(1)))
      return own[0].colormatrix;
    if (given(1))
      return own[1].colormatrix;
  }
  return file.color.cam_xyz;
}

} // namespace

extern "C" {

struct StarLineDetails {
  char maker[64];
  char model[64];
  uint32_t width, height;
  uint32_t crop_left, crop_top, crop_width, crop_height;
  int32_t flip;
  uint32_t colours;
  uint32_t filters;
  char xtrans[6][6];
  float as_shot[4];
  float xyz_to_camera[4][3];
  uint32_t unusual;
  uint32_t dng;
};

struct StarLineValues {
  const uint16_t *values;
  uint32_t rows, columns;
  uint32_t row_length;
  uint32_t values_per_point;
  uint32_t black;
  uint32_t black_by_colour[4];
  uint32_t black_rows, black_columns;
  const uint32_t *black_pattern;
  uint32_t white;
};

#ifdef _WIN32
typedef wchar_t path_char;
#else
typedef char path_char;
#endif

LibRaw *star_line_raw_new() {
  try {
    return new (std::nothrow) LibRaw(LIBRAW_OPTIONS_NO_DATAERR_CALLBACK);
  } catch (...) {
    return nullptr;
  }
}

void star_line_raw_free(LibRaw *raw) { delete raw; }

int star_line_raw_open(LibRaw *raw, const path_char *file, StarLineDetails *details) {
  int result;
  try {
    result = raw->open_file(file);
  } catch (...) {
    return LIBRAW_UNSPECIFIED_ERROR;
  }
  if (result != LIBRAW_SUCCESS)
    return result;

  const libraw_iparams_t &camera = raw->imgdata.idata;
  const libraw_image_sizes_t &sizes = raw->imgdata.sizes;
  const libraw_colordata_t &colour = raw->imgdata.color;
  // LibRaw tidies up the names of the brands it knows, and leaves this empty for others.
  copy_text(details->maker, camera.normalized_make[0] ? camera.normalized_make : camera.make);
  copy_text(details->model, camera.normalized_model);
  details->flip = sizes.flip;
  details->colours = camera.colors;
  details->filters = camera.filters;
  std::memcpy(details->xtrans, camera.xtrans, sizeof details->xtrans);
  std::memcpy(details->as_shot, colour.cam_mul, sizeof details->as_shot);
  std::memcpy(details->xyz_to_camera, daylight_matrix(raw->imgdata), sizeof details->xyz_to_camera);
  details->unusual = raw->is_sraw() || raw->is_nikon_sraw() || raw->is_fuji_rotated() ||
                     camera.is_foveon || sizes.pixel_aspect != 1;

  details->dng = camera.dng_version != 0;

  // The part the camera itself shows. Its place is counted from the corner of the whole sensor, and
  // only a crop that lies inside the visible part is passed on.
  details->width = sizes.width;
  details->height = sizes.height;
  details->crop_left = details->crop_top = 0;
  details->crop_width = sizes.width;
  details->crop_height = sizes.height;
  const libraw_raw_inset_crop_t &crop = sizes.raw_inset_crops[0];
  if (crop.cleft < 0xffff && crop.ctop < 0xffff && crop.cwidth && crop.cheight &&
      crop.cleft >= sizes.left_margin && crop.ctop >= sizes.top_margin &&
      crop.cleft + crop.cwidth <= sizes.left_margin + sizes.width &&
      crop.ctop + crop.cheight <= sizes.top_margin + sizes.height) {
    details->crop_left = crop.cleft - sizes.left_margin;
    details->crop_top = crop.ctop - sizes.top_margin;
    details->crop_width = crop.cwidth;
    details->crop_height = crop.cheight;
  }
  return LIBRAW_SUCCESS;
}

// The values belong to `raw` and live as long as it does.
int star_line_raw_unpack(LibRaw *raw, StarLineValues *values) {
  int result;
  try {
    result = raw->unpack();
  } catch (...) {
    return LIBRAW_UNSPECIFIED_ERROR;
  }
  if (result != LIBRAW_SUCCESS)
    return result;
  // LibRaw carries on after damaged parts and only counts them.
  if (raw->error_count() > 0)
    return LIBRAW_DATA_ERROR;

  const libraw_rawdata_t &data = raw->imgdata.rawdata;
  const libraw_image_sizes_t &sizes = data.sizes;
  const libraw_colordata_t &colour = data.color;
  const uint16_t *all;
  if (data.raw_image) {
    values->values_per_point = 1;
    all = data.raw_image;
  } else if (data.color3_image) {
    values->values_per_point = 3;
    all = data.color3_image[0];
  } else if (data.color4_image) {
    values->values_per_point = 4;
    all = data.color4_image[0];
  } else {
    return LIBRAW_FILE_UNSUPPORTED;
  }
  // How much there is to the right of the margin and below it. A damaged file can claim more.
  if (sizes.top_margin >= sizes.raw_height || sizes.left_margin >= sizes.raw_width ||
      sizes.raw_pitch / 2 < sizes.raw_width * values->values_per_point)
    return LIBRAW_DATA_ERROR;
  values->rows = sizes.raw_height - sizes.top_margin;
  values->columns = sizes.raw_width - sizes.left_margin;
  values->row_length = sizes.raw_pitch / 2;
  values->values = all + size_t(sizes.top_margin) * values->row_length +
                   size_t(sizes.left_margin) * values->values_per_point;
  if (size_t(colour.cblack[4]) * colour.cblack[5] > LIBRAW_CBLACK_SIZE - 6)
    return LIBRAW_DATA_ERROR;
  values->black = colour.black;
  for (int i = 0; i < 4; i++)
    values->black_by_colour[i] = colour.cblack[i];
  values->black_rows = colour.cblack[4];
  values->black_columns = colour.cblack[5];
  values->black_pattern = colour.cblack + 6;
  values->white = colour.maximum;
  return LIBRAW_SUCCESS;
}
}
