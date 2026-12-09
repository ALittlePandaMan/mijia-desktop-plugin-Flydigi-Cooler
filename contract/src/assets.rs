use super::{
    invalid,
    package::{read_member, Manifest},
    Result,
};
use std::{collections::BTreeSet, io::Cursor};

type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;
pub const MAX_IMAGE: usize = 1024 * 1024;
const TOTAL: usize = 8 * 1024 * 1024;

pub fn validate(zip: &mut Archive<'_>, manifest: &Manifest) -> Result<()> {
    let assets = manifest.extensions.assets();
    let pages: Vec<_> = manifest.extensions.views.values().filter_map(|view| view.detail_page.as_ref()).collect();
    let detail: BTreeSet<_> = pages.iter().flat_map(|page| page.files.iter().map(String::as_str)).collect();
    let expected: BTreeSet<_> = assets
        .iter()
        .copied()
        .chain(detail.iter().copied())
        .chain(["manifest.json", "adapter.wasm"])
        .collect();
    if detail.len() > crate::detail::MAX_FILES || expected.len() != zip.len() || zip.has_duplicate_names()
        || zip
            .file_names()
            .any(|n| !n.is_ok_and(|s| expected.contains(s.as_ref())))
    {
        return Err(invalid("插件包包含重复、未声明或缺失的文件。"));
    }
    let mut size = 0;
    for path in assets {
        let data = read_member(zip, path, MAX_IMAGE)?;
        size += data.len();
        if size > TOTAL {
            return Err(invalid("插件图片总大小超过 8 MiB。"));
        }
        if !valid_image(path, &data) {
            return Err(invalid(&format!("{path} 的图片格式或尺寸无效。")));
        }
    }
    let mut bytes = 0;
    for file in detail {
        let data = read_member(zip, file, crate::detail::MAX_FILE)?;
        bytes += data.len();
        if bytes > crate::detail::MAX_TOTAL {
            return Err(invalid("独立详情页资源总大小超过 4 MiB。"));
        }
        for page in pages.iter().filter(|page| page.files.iter().any(|path| path == file)) {
            crate::detail::validate_file(file, &data, &page.files)?;
        }
    }
    Ok(())
}

pub(crate) fn valid_image(path: &str, data: &[u8]) -> bool {
    let format = if path.ends_with(".png") { image::ImageFormat::Png } else { image::ImageFormat::WebP };
    image::ImageReader::with_format(Cursor::new(data), format).into_dimensions()
        .is_ok_and(|(w, h)| (1..=2048).contains(&w) && (1..=2048).contains(&h))
}
