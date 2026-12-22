// The few things we ask of LibRaw, with C types that Rust can call. The structs are repeated in lib.rs.
//
// Serial numbers and locations stay behind here: nothing in this file passes them on.

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <map>
#include <new>
#include <set>
#include <vector>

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

const unsigned NO_PATTERN = 0, X_TRANS = 9; // instead of a pattern in `filters`
const int PANASONIC = -1;                   // LibRaw doesn't number the directories of these files
const int UNKNOWN = -1;

// LibRaw looks up each colour of the colour pattern in a table that it only fills in part. If a damaged
// file names any other colour, LibRaw 0.22.3 takes whatever was in memory there, and the same file is
// accepted one time and refused the next. This keeps track of what LibRaw has filled in, to find such files.
// The rules are those of `parse_tiff_ifd` and `apply_tiff` in LibRaw's `tiff.cpp`.
class RawFile : public LibRaw {
public:
  RawFile() : LibRaw(LIBRAW_OPTIONS_NO_DATAERR_CALLBACK) { set_exifparser_handler(before_tag, this); }

  // Whether the pattern LibRaw settled on depends on what was in memory. Ask after opening the file.
  bool pattern_depends_on_chance() const {
    if (!imgdata.idata.dng_version)
      return imgdata.idata.filters != NO_PATTERN && imgdata.idata.filters != X_TRANS && last_is_by_chance;

    // In a DNG, LibRaw takes the pattern from the directory with the photo.
    const int bayer_or_x_trans = 32803, all_colours = 34892;
    int photo = libraw_internal_data.unpacker_data.dng_frames[0] >> 8 & 0xff;
    if (tiff_ifd[photo].samples == 2)
      return last_is_by_chance;
    if (tiff_ifd[photo].phint == all_colours)
      return false;
    if (!tiff_ifd[photo].t_filters && tiff_ifd[photo].phint == bayer_or_x_trans &&
        tiff_ifd[0].phint == bayer_or_x_trans)
      photo = 0;
    return tiff_ifd[photo].t_filters != X_TRANS && (is_by_chance(photo) || is_by_chance(PANASONIC));
  }

private:
  struct Directory {
    std::vector<int> pattern = std::vector<int>(16, UNKNOWN);
    std::vector<int> colours = {0, 1, 2, 3};
    std::set<int> filled_in;
    bool is_by_chance = false;
  };

  // LibRaw calls this for every tag, right before it reads the tag itself.
  static void before_tag(void *raw, int tag, int, int length, unsigned, void *file, INT64) {
    // LibRaw adds the number of the directory, from 1 on, or a 3 for Panasonic's. Other places have tags
    // with the same numbers, and those mean something else.
    const int place = tag >> 16;
    if (place == 3 || (place > 0 && place % 16 == 0))
      static_cast<RawFile *>(raw)->look(place == 3 ? PANASONIC : place / 16 - 1, tag & 0xffff,
                                        static_cast<unsigned>(length),
                                        *static_cast<LibRaw_abstract_datastream *>(file));
  }

  void look(int number, int tag, unsigned length, LibRaw_abstract_datastream &file) {
    const int cfa_pattern = 33422, kodak_pattern = 64777, cfa_plane_color = 50710;
    const bool is_x_trans = imgdata.idata.filters == X_TRANS;
    unsigned count = 0;
    if (tag == kodak_pattern || (tag == cfa_pattern && !is_x_trans)) {
      if (length == 0)
        return;
      Directory &directory = directories[number];
      if (length == 36) { // X-Trans, which needs no table
        directory.is_by_chance = last_is_by_chance = false;
        return;
      }
      directory.pattern.resize(length < 16 ? length : 16, UNKNOWN);
      read(directory.pattern, directory.pattern.size(), file);
      std::set<int> named;
      for (int colour : directory.pattern)
        if (colour >= 0 && colour < 32 && named.size() < 4)
          named.insert(colour);
      if (named == std::set<int>{3, 4, 5}) // cyan, magenta and yellow
        directory.colours = {3, 4, 5, directory.colours[3]};
      if (named == std::set<int>{1, 3, 4, 5}) // and green
        directory.colours = {5, 3, 4, 1};
      count = named.size();
    } else if (tag == cfa_plane_color && !is_x_trans) {
      count = length < 4 ? length : 4;
      read(directories[number].colours, count, file);
    } else {
      return;
    }

    Directory &directory = directories[number];
    directory.filled_in.insert(directory.colours.begin(), directory.colours.begin() + count);
    directory.is_by_chance = last_is_by_chance =
        std::any_of(directory.pattern.begin(), directory.pattern.end(),
                    [&](int colour) { return !directory.filled_in.count(colour); });
  }

  // Replaces the first `count` values. Those after the end of the file stay as they are.
  static void read(std::vector<int> &values, size_t count, LibRaw_abstract_datastream &file) {
    uint8_t found[16];
    const int read = file.read(found, 1, count);
    std::copy_n(found, read > 0 ? read : 0, values.begin());
  }

  bool is_by_chance(int number) const {
    const auto directory = directories.find(number);
    return directory != directories.end() && directory->second.is_by_chance;
  }

  std::map<int, Directory> directories; // by number, only those with a pattern or its colours
  bool last_is_by_chance = false;
};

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

RawFile *star_line_raw_new() {
  try {
    return new (std::nothrow) RawFile;
  } catch (...) {
    return nullptr;
  }
}

void star_line_raw_free(RawFile *raw) { delete raw; }

int star_line_raw_open(RawFile *raw, const path_char *file, StarLineDetails *details) {
  int result;
  try {
    result = raw->open_file(file);
    if (result == LIBRAW_SUCCESS && raw->pattern_depends_on_chance())
      result = LIBRAW_DATA_ERROR;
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
int star_line_raw_unpack(RawFile *raw, StarLineValues *values) {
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
