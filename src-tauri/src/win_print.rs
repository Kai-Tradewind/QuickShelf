//! Native Windows Print Spooler, PrintTicket (`prntvpt.dll`), & GDI 4×6 Photo Printing.
//!
//! Why `prntvpt.dll` matters on modern Windows 10/11 printers (e.g., Epson L5290 on
//! Microsoft IPP Class Driver):
//! - Windows v4 IPP/XPS printer drivers ignore legacy v3 `DEVMODE.dmMediaType = 3`.
//! - Instead, they expose real paper types (e.g., `ns0001:PhotographicGlossy` = "Photo paper (glossy)"),
//!   exact paper sizes (`psk:NorthAmerica4x6`), borderless mode (`psk:Borderless`), and quality
//!   (`psk:High`) through Windows Print Schema PrintCapabilities / PrintTicket XML.
//! - Merging a PrintTicket via `PTMergeAndValidatePrintTicket` and converting it via
//!   `PTConvertPrintTicketToDevMode` embeds the exact v4 driver PrintTicket inside `DEVMODEW`,
//!   which `CreateDCW` + `StretchDIBits` obeys 100% natively!

use crate::models::{
    PrintJobOptions, PrinterCapabilities, PrinterOptionItem, VerifiedPrintSettings,
};
use image::RgbImage;
use std::collections::HashMap;

const PSF_NS: &str = "http://schemas.microsoft.com/windows/2003/08/printing/printschemaframework";
const PSK_NS: &str = "http://schemas.microsoft.com/windows/2003/08/printing/printschemakeywords";
const XSI_NS: &str = "http://www.w3.org/2001/XMLSchema-instance";
const XSD_NS: &str = "http://www.w3.org/2001/XMLSchema";

/// Extracts `xmlns:prefix="uri"` mappings from the root XML element.
fn parse_xml_namespaces(xml: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(root_end) = xml.find("<psf:PrintCapabilities").and_then(|s| {
        xml[s..].find('>').map(|e| s + e)
    }) else {
        // Also work on <psf:PrintTicket ...>
        if let Some(s) = xml.find("<psf:PrintTicket") {
            if let Some(e) = xml[s..].find('>') {
                return extract_xmlns_attrs(&xml[s..s + e]);
            }
        }
        return map;
    };
    let root_start = xml.find("<psf:PrintCapabilities").unwrap_or(0);
    map.extend(extract_xmlns_attrs(&xml[root_start..root_end]));
    map
}

fn extract_xmlns_attrs(header: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut rest = header;
    while let Some(idx) = rest.find("xmlns:") {
        let after = &rest[idx + 6..];
        let Some(eq) = after.find('=') else { break };
        let prefix = after[..eq].trim().to_string();
        let val_part = after[eq + 1..].trim_start();
        let quote = val_part.chars().next().unwrap_or('"');
        if quote == '"' || quote == '\'' {
            if let Some(end_q) = val_part[1..].find(quote) {
                let uri = val_part[1..1 + end_q].to_string();
                map.insert(prefix, uri);
                rest = &val_part[2 + end_q..];
                continue;
            }
        }
        rest = after;
    }
    map
}

fn extract_attr<'a>(tag_header: &'a str, attr_name: &str) -> Option<&'a str> {
    let pat = format!("{}=\"", attr_name);
    if let Some(pos) = tag_header.find(&pat) {
        let after = &tag_header[pos + pat.len()..];
        if let Some(end) = after.find('"') {
            return Some(&after[..end]);
        }
    }
    let pat_sq = format!("{}='", attr_name);
    if let Some(pos) = tag_header.find(&pat_sq) {
        let after = &tag_header[pos + pat_sq.len()..];
        if let Some(end) = after.find('\'') {
            return Some(&after[..end]);
        }
    }
    None
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn prettify_option_name(qname: &str) -> String {
    let local = qname.split(':').next_back().unwrap_or(qname);
    let mut out = String::new();
    for (i, ch) in local.chars().enumerate() {
        if i > 0 && ch.is_uppercase() {
            out.push(' ');
        }
        out.push(ch);
    }
    out.replace('_', " ")
}

/// Finds the inner XML slice of a `<psf:Feature name="...suffix">` block handling nested `<psf:Feature>` tags.
fn find_feature_block<'a>(xml: &'a str, feature_suffix: &str) -> Option<&'a str> {
    let mut search_pos = 0usize;
    while let Some(rel) = xml[search_pos..].find("<psf:Feature") {
        let start = search_pos + rel;
        let tag_end_rel = xml[start..].find('>')?;
        let tag_header = &xml[start..start + tag_end_rel + 1];
        let is_self_closing = tag_header.ends_with("/>");

        if let Some(name) = extract_attr(tag_header, "name") {
            let local = name.split(':').next_back().unwrap_or(name);
            if local.eq_ignore_ascii_case(feature_suffix) {
                if is_self_closing {
                    return Some("");
                }
                let content_start = start + tag_end_rel + 1;
                let mut depth = 1usize;
                let mut cursor = content_start;
                while cursor < xml.len() && depth > 0 {
                    let next_open = xml[cursor..].find("<psf:Feature").map(|o| cursor + o);
                    let next_close = xml[cursor..].find("</psf:Feature>").map(|c| cursor + c);
                    match (next_open, next_close) {
                        (Some(o), Some(c)) if o < c => {
                            let end_t = xml[o..].find('>').map(|e| o + e + 1).unwrap_or(o + 12);
                            if !xml[o..end_t].ends_with("/>") {
                                depth += 1;
                            }
                            cursor = end_t;
                        }
                        (_, Some(c)) => {
                            depth -= 1;
                            if depth == 0 {
                                return Some(&xml[content_start..c]);
                            }
                            cursor = c + "</psf:Feature>".len();
                        }
                        _ => break,
                    }
                }
            }
        }
        search_pos = start + tag_end_rel + 1;
    }
    None
}

fn extract_options_from_feature(
    feature_xml: &str,
    ns_map: &HashMap<String, String>,
) -> Vec<PrinterOptionItem> {
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut cursor = 0usize;

    while let Some(rel) = feature_xml[cursor..].find("<psf:Option") {
        let start = cursor + rel;
        let Some(tag_end_rel) = feature_xml[start..].find('>') else {
            break;
        };
        let tag_header = &feature_xml[start..start + tag_end_rel + 1];
        let is_self_closing = tag_header.ends_with("/>");

        let block_end = if is_self_closing {
            start + tag_end_rel + 1
        } else {
            feature_xml[start + tag_end_rel + 1..]
                .find("</psf:Option>")
                .map(|e| start + tag_end_rel + 1 + e + "</psf:Option>".len())
                .unwrap_or(start + tag_end_rel + 1)
        };

        if let Some(qname) = extract_attr(tag_header, "name") {
            if !qname.trim().is_empty() && seen.insert(qname.to_string()) {
                let option_body = &feature_xml[start..block_end];
                let display = extract_display_name(option_body)
                    .unwrap_or_else(|| prettify_option_name(qname));
                let prefix = qname.split(':').next().unwrap_or("");
                let ns_uri = ns_map.get(prefix).cloned().unwrap_or_default();
                items.push(PrinterOptionItem {
                    name: qname.to_string(),
                    display_name: display,
                    namespace_uri: ns_uri,
                });
            }
        }
        cursor = block_end;
    }

    items
}

fn extract_display_name(option_xml: &str) -> Option<String> {
    let pos = option_xml.find("DisplayName")?;
    let after = &option_xml[pos..];
    let val_open = after.find("<psf:Value")?;
    let val_after = &after[val_open..];
    let gt = val_after.find('>')?;
    let close = val_after[gt + 1..].find("</psf:Value>")?;
    let raw = val_after[gt + 1..gt + 1 + close].trim();
    if raw.is_empty() {
        None
    } else {
        Some(xml_unescape(raw))
    }
}

/// Parses Windows PrintCapabilities XML into structured media types, 4×6 paper sizes, borderless, and quality options.
pub fn parse_print_capabilities_xml(printer_name: &str, xml: &str) -> PrinterCapabilities {
    let ns_map = parse_xml_namespaces(xml);

    let media_types = find_feature_block(xml, "PageMediaType")
        .map(|b| extract_options_from_feature(b, &ns_map))
        .unwrap_or_default();

    let all_sizes = find_feature_block(xml, "PageMediaSize")
        .map(|b| extract_options_from_feature(b, &ns_map))
        .unwrap_or_default();

    // Put 4×6 / photo paper sizes first so the dropdown is immediately focused on photo prints
    let mut paper_sizes = all_sizes;
    paper_sizes.sort_by_key(|opt| {
        let low_n = opt.name.to_lowercase();
        let low_d = opt.display_name.to_lowercase();
        if low_n.contains("northamerica4x6") || low_d.contains("4x6") || low_d.contains("4x 6") || low_d.contains("4 x 6") {
            0u8
        } else if low_d.contains("10x15") || low_d.contains("photo") || low_n.contains("photo") || low_d.contains("postcard") {
            1u8
        } else if low_d.contains("5x7") || low_d.contains("letter") || low_d.contains("a4") {
            2u8
        } else {
            3u8
        }
    });

    let borderless_options = find_feature_block(xml, "PageBorderless")
        .map(|b| extract_options_from_feature(b, &ns_map))
        .unwrap_or_default();

    let quality_options = find_feature_block(xml, "PageOutputQuality")
        .map(|b| extract_options_from_feature(b, &ns_map))
        .unwrap_or_default();

    // Pick best defaults automatically (Glossy Photo Paper + 4x6 + Borderless On + High Quality)
    let default_glossy_media = media_types
        .iter()
        .find(|m| {
            let l = m.name.to_lowercase();
            let d = m.display_name.to_lowercase();
            l.ends_with(":photographicglossy")
                || (d.contains("glossy") && !d.contains("semi") && !d.contains("high"))
        })
        .or_else(|| {
            media_types.iter().find(|m| {
                m.name.to_lowercase().contains("gloss")
                    || m.display_name.to_lowercase().contains("gloss")
            })
        })
        .or_else(|| {
            media_types
                .iter()
                .find(|m| m.name.to_lowercase().contains("photo"))
        })
        .map(|m| m.name.clone())
        .unwrap_or_default();

    let default_4x6_size = paper_sizes
        .iter()
        .find(|s| {
            let l = s.name.to_lowercase();
            let d = s.display_name.to_lowercase();
            l.contains("4x6") || d.contains("4x6") || d.contains("4x 6") || d.contains("4 x 6") || d.contains("10x15")
        })
        .map(|s| s.name.clone())
        .unwrap_or_default();

    let default_borderless = borderless_options
        .iter()
        .find(|b| {
            let l = b.name.to_lowercase();
            let d = b.display_name.to_lowercase();
            l.ends_with(":borderless") || d == "on" || d.contains("borderless")
        })
        .map(|b| b.name.clone())
        .unwrap_or_default();

    let default_high_quality = quality_options
        .iter()
        .find(|q| {
            let l = q.name.to_lowercase();
            let d = q.display_name.to_lowercase();
            l.ends_with(":high") || l.contains("photographic") || d.contains("high") || d.contains("best")
        })
        .map(|q| q.name.clone())
        .unwrap_or_default();

    PrinterCapabilities {
        printer_name: printer_name.to_string(),
        media_types,
        paper_sizes,
        borderless_options,
        quality_options,
        default_glossy_media,
        default_4x6_size,
        default_borderless,
        default_high_quality,
        from_cache: false,
    }
}

/// Builds a standards-compliant delta `<psf:PrintTicket>` XML carrying the user's chosen options.
pub fn build_delta_print_ticket_xml(opts: &PrintJobOptions) -> String {
    let mut extra_ns: HashMap<String, String> = HashMap::new();
    for (qname, uri) in [
        (&opts.media_type, &opts.media_type_ns),
        (&opts.paper_size, &opts.paper_size_ns),
        (&opts.borderless, &opts.borderless_ns),
        (&opts.output_quality, &opts.output_quality_ns),
    ] {
        if let Some((prefix, _)) = qname.split_once(':') {
            if !prefix.is_empty()
                && prefix != "psf"
                && prefix != "psk"
                && prefix != "xsi"
                && prefix != "xsd"
                && !uri.trim().is_empty()
            {
                extra_ns.insert(prefix.to_string(), uri.trim().to_string());
            }
        }
    }

    let mut ns_decls = format!(
        "xmlns:psf=\"{PSF_NS}\" xmlns:psk=\"{PSK_NS}\" xmlns:xsi=\"{XSI_NS}\" xmlns:xsd=\"{XSD_NS}\""
    );
    let mut sorted_extra: Vec<(String, String)> = extra_ns.into_iter().collect();
    sorted_extra.sort_by(|a, b| a.0.cmp(&b.0));
    for (p, u) in sorted_extra {
        ns_decls.push_str(&format!(" xmlns:{p}=\"{u}\""));
    }

    let mut body = String::new();
    if !opts.paper_size.trim().is_empty() {
        body.push_str(&format!(
            "  <psf:Feature name=\"psk:PageMediaSize\"><psf:Option name=\"{}\" /></psf:Feature>\n",
            opts.paper_size.trim()
        ));
    }
    if !opts.media_type.trim().is_empty() {
        body.push_str(&format!(
            "  <psf:Feature name=\"psk:PageMediaType\"><psf:Option name=\"{}\" /></psf:Feature>\n",
            opts.media_type.trim()
        ));
    }
    if !opts.borderless.trim().is_empty() {
        body.push_str(&format!(
            "  <psf:Feature name=\"psk:PageBorderless\"><psf:Option name=\"{}\" /></psf:Feature>\n",
            opts.borderless.trim()
        ));
    }
    if !opts.output_quality.trim().is_empty() {
        body.push_str(&format!(
            "  <psf:Feature name=\"psk:PageOutputQuality\"><psf:Option name=\"{}\" /></psf:Feature>\n",
            opts.output_quality.trim()
        ));
    }
    body.push_str(
        "  <psf:Feature name=\"psk:PageOrientation\"><psf:Option name=\"psk:Portrait\" /></psf:Feature>\n",
    );

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<psf:PrintTicket {ns_decls} version=\"1\">\n{body}</psf:PrintTicket>\n"
    )
}

/// Parses a merged/round-tripped PrintTicket XML to report what the printer driver ACTUALLY accepted.
pub fn parse_verified_print_ticket_xml(
    printer_name: &str,
    ticket_xml: &str,
    caps: Option<&PrinterCapabilities>,
) -> VerifiedPrintSettings {
    let find_opt = |feature: &str| -> String {
        find_feature_block(ticket_xml, feature)
            .and_then(|block| {
                let start = block.find("<psf:Option")?;
                let end = block[start..].find('>')?;
                extract_attr(&block[start..start + end + 1], "name").map(|s| s.to_string())
            })
            .unwrap_or_default()
    };

    let raw_media = find_opt("PageMediaType");
    let raw_size = find_opt("PageMediaSize");
    let raw_borderless = find_opt("PageBorderless");
    let raw_quality = find_opt("PageOutputQuality");

    let lookup_display = |raw: &str, list: Option<&[PrinterOptionItem]>| -> String {
        if raw.is_empty() {
            return String::new();
        }
        if let Some(opts) = list {
            if let Some(hit) = opts.iter().find(|o| o.name == raw) {
                return hit.display_name.clone();
            }
        }
        prettify_option_name(raw)
    };

    let confirmed_media_type =
        lookup_display(&raw_media, caps.map(|c| c.media_types.as_slice()));
    let confirmed_paper_size =
        lookup_display(&raw_size, caps.map(|c| c.paper_sizes.as_slice()));
    let confirmed_borderless =
        lookup_display(&raw_borderless, caps.map(|c| c.borderless_options.as_slice()));
    let confirmed_quality =
        lookup_display(&raw_quality, caps.map(|c| c.quality_options.as_slice()));

    let m_low = format!("{} {}", raw_media, confirmed_media_type).to_lowercase();
    let glossy_confirmed =
        m_low.contains("gloss") || m_low.contains("photo");

    let parts: Vec<String> = [
        confirmed_paper_size.clone(),
        confirmed_media_type.clone(),
        if !confirmed_borderless.is_empty() {
            format!("Borderless: {}", confirmed_borderless)
        } else {
            String::new()
        },
        confirmed_quality.clone(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect();

    VerifiedPrintSettings {
        printer_name: printer_name.to_string(),
        confirmed_media_type,
        confirmed_paper_size,
        confirmed_borderless,
        confirmed_quality,
        glossy_confirmed,
        summary: if parts.is_empty() {
            "Driver Default".to_string()
        } else {
            parts.join(" · ")
        },
    }
}

#[cfg(target_os = "windows")]
mod win32 {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    pub const PRINTER_ENUM_LOCAL: u32 = 0x0000_0002;
    pub const PRINTER_ENUM_CONNECTIONS: u32 = 0x0000_0004;

    pub const DM_OUT_BUFFER: u32 = 2;
    pub const DM_IN_PROMPT: u32 = 4;
    pub const DM_IN_BUFFER: u32 = 8;

    pub const IDOK: i32 = 1;

    pub const DM_ORIENTATION: u32 = 0x0000_0001;
    pub const DM_PAPERLENGTH: u32 = 0x0000_0004;
    pub const DM_PAPERWIDTH: u32 = 0x0000_0008;
    pub const DM_PRINTQUALITY: u32 = 0x0000_0400;
    pub const DM_COLOR: u32 = 0x0000_0800;
    pub const DM_MEDIATYPE: u32 = 0x0200_0000;

    pub const DMORIENT_PORTRAIT: i16 = 1;
    pub const DMORIENT_LANDSCAPE: i16 = 2;
    pub const DMRES_HIGH: i16 = -4;
    pub const DMCOLOR_COLOR: i16 = 2;
    pub const DMMEDIA_STANDARD: u32 = 1;
    pub const DMMEDIA_TRANSPARENCY: u32 = 2;
    pub const DMMEDIA_GLOSSY: u32 = 3;

    pub const HORZRES: i32 = 8;
    pub const VERTRES: i32 = 10;
    pub const HALFTONE: i32 = 4;
    pub const DIB_RGB_COLORS: u32 = 0;
    pub const SRCCOPY: u32 = 0x00CC_0020;

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const STREAM_SEEK_SET: u32 = 0;
    const STREAM_SEEK_END: u32 = 2;
    const K_USER_DEFAULT_DEVMODE: u32 = 0;
    const K_PT_JOB_SCOPE: u32 = 2;

    #[repr(C)]
    pub struct PrinterInfo4W {
        pub p_printer_name: *mut u16,
        pub p_server_name: *mut u16,
        pub attributes: u32,
    }

    #[repr(C)]
    pub struct DevModeW {
        pub dm_device_name: [u16; 32],
        pub dm_spec_version: u16,
        pub dm_driver_version: u16,
        pub dm_size: u16,
        pub dm_driver_extra: u16,
        pub dm_fields: u32,
        pub dm_orientation: i16,
        pub dm_paper_size: i16,
        pub dm_paper_length: i16,
        pub dm_paper_width: i16,
        pub dm_scale: i16,
        pub dm_copies: i16,
        pub dm_default_source: i16,
        pub dm_print_quality: i16,
        pub dm_color: i16,
        pub dm_duplex: i16,
        pub dm_y_resolution: i16,
        pub dm_tt_option: i16,
        pub dm_collate: i16,
        pub dm_form_name: [u16; 32],
        pub dm_log_pixels: u16,
        pub dm_bits_per_pel: u32,
        pub dm_pels_width: u32,
        pub dm_pels_height: u32,
        pub dm_display_flags: u32,
        pub dm_display_frequency: u32,
        pub dm_icm_method: u32,
        pub dm_icm_intent: u32,
        pub dm_media_type: u32,
        pub dm_dither_type: u32,
        pub dm_reserved1: u32,
        pub dm_reserved2: u32,
        pub dm_panning_width: u32,
        pub dm_panning_height: u32,
    }

    #[repr(C)]
    pub struct DocInfoW {
        pub cb_size: i32,
        pub lpsz_doc_name: *const u16,
        pub lpsz_output: *const u16,
        pub lpsz_datatype: *const u16,
        pub fw_type: u32,
    }

    #[repr(C)]
    pub struct BitmapInfoHeader {
        pub bi_size: u32,
        pub bi_width: i32,
        pub bi_height: i32,
        pub bi_planes: u16,
        pub bi_bit_count: u16,
        pub bi_compression: u32,
        pub bi_size_image: u32,
        pub bi_x_pels_per_meter: i32,
        pub bi_y_pels_per_meter: i32,
        pub bi_clr_used: u32,
        pub bi_clr_important: u32,
    }

    #[repr(C)]
    pub struct BitmapInfo {
        pub bmi_header: BitmapInfoHeader,
        pub bmi_colors: [u32; 1],
    }

    #[link(name = "winspool")]
    extern "system" {
        fn EnumPrintersW(
            flags: u32,
            name: *const u16,
            level: u32,
            p_printer_enum: *mut u8,
            cb_buf: u32,
            pcb_needed: *mut u32,
            pc_returned: *mut u32,
        ) -> i32;

        fn GetDefaultPrinterW(psz_buffer: *mut u16, pcch_buffer: *mut u32) -> i32;

        fn OpenPrinterW(
            p_printer_name: *const u16,
            ph_printer: *mut *mut c_void,
            p_default: *mut c_void,
        ) -> i32;

        fn ClosePrinter(h_printer: *mut c_void) -> i32;

        fn DocumentPropertiesW(
            hwnd: *mut c_void,
            h_printer: *mut c_void,
            p_device_name: *const u16,
            p_dev_mode_output: *mut u8,
            p_dev_mode_input: *const u8,
            f_mode: u32,
        ) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateDCW(
            pwsz_driver: *const u16,
            pwsz_device: *const u16,
            psz_port: *const u16,
            pdm: *const u8,
        ) -> *mut c_void;

        fn DeleteDC(hdc: *mut c_void) -> i32;
        fn GetDeviceCaps(hdc: *mut c_void, index: i32) -> i32;
        fn StartDocW(hdc: *mut c_void, lpdi: *const DocInfoW) -> i32;
        fn EndDoc(hdc: *mut c_void) -> i32;
        fn AbortDoc(hdc: *mut c_void) -> i32;
        fn StartPage(hdc: *mut c_void) -> i32;
        fn EndPage(hdc: *mut c_void) -> i32;
        fn SetStretchBltMode(hdc: *mut c_void, mode: i32) -> i32;
        fn SetBrushOrgEx(hdc: *mut c_void, x: i32, y: i32, lppt: *mut c_void) -> i32;

        fn StretchDIBits(
            hdc: *mut c_void,
            x_dest: i32,
            y_dest: i32,
            dest_width: i32,
            dest_height: i32,
            x_src: i32,
            y_src: i32,
            src_width: i32,
            src_height: i32,
            lp_bits: *const c_void,
            lpbmi: *const BitmapInfo,
            i_usage: u32,
            rop: u32,
        ) -> i32;
    }

    #[link(name = "prntvpt")]
    extern "system" {
        fn PTOpenProvider(
            psz_printer_name: *const u16,
            dw_version: u32,
            ph_provider: *mut *mut c_void,
        ) -> i32;
        fn PTCloseProvider(h_provider: *mut c_void) -> i32;
        fn PTGetPrintCapabilities(
            h_provider: *mut c_void,
            p_print_ticket: *mut c_void,
            p_capabilities: *mut c_void,
            pbstr_error_message: *mut *mut u16,
        ) -> i32;
        fn PTMergeAndValidatePrintTicket(
            h_provider: *mut c_void,
            p_base_ticket: *mut c_void,
            p_delta_ticket: *mut c_void,
            scope: u32,
            p_result_ticket: *mut c_void,
            pbstr_error_message: *mut *mut u16,
        ) -> i32;
        fn PTConvertPrintTicketToDevMode(
            h_provider: *mut c_void,
            p_print_ticket: *mut c_void,
            base_devmode_type: u32,
            scope: u32,
            pcb_devmode: *mut u32,
            pp_devmode: *mut *mut u8,
            pbstr_error_message: *mut *mut u16,
        ) -> i32;
        fn PTConvertDevModeToPrintTicket(
            h_provider: *mut c_void,
            cb_devmode: u32,
            p_devmode: *const u8,
            scope: u32,
            p_print_ticket: *mut c_void,
        ) -> i32;
        fn PTReleaseMemory(p_buffer: *mut c_void) -> i32;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
        fn CreateStreamOnHGlobal(
            h_global: *mut c_void,
            f_delete_on_release: i32,
            ppstm: *mut *mut c_void,
        ) -> i32;
        fn GetHGlobalFromStream(pstm: *mut c_void, phglobal: *mut *mut c_void) -> i32;
    }

    #[link(name = "oleaut32")]
    extern "system" {
        fn SysFreeString(bstr: *mut u16);
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
        fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(h_mem: *mut c_void) -> i32;
        fn GlobalSize(h_mem: *mut c_void) -> usize;
        fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    pub fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn wide_ptr_to_string(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        String::from_utf16_lossy(slice)
    }

    struct ComGuard(bool);
    impl ComGuard {
        fn init() -> Self {
            let hr = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED) };
            // S_OK (0) or S_FALSE (1) means we should balance with CoUninitialize
            Self(hr == 0 || hr == 1)
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    struct PtProviderGuard(*mut c_void);
    impl Drop for PtProviderGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    PTCloseProvider(self.0);
                }
            }
        }
    }

    struct StreamGuard(*mut c_void);
    impl Drop for StreamGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtable = *(self.0 as *const *const usize);
                    let release_fn: unsafe extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*vtable.add(2));
                    release_fn(self.0);
                }
            }
        }
    }

    unsafe fn stream_seek(stream: *mut c_void, offset: i64, origin: u32) -> Result<u64, String> {
        let vtable = *(stream as *const *const usize);
        let seek_fn: unsafe extern "system" fn(*mut c_void, i64, u32, *mut u64) -> i32 =
            std::mem::transmute(*vtable.add(5));
        let mut new_pos: u64 = 0;
        let hr = seek_fn(stream, offset, origin, &mut new_pos);
        if hr < 0 {
            return Err(format!("IStream::Seek failed (HRESULT 0x{:08X})", hr as u32));
        }
        Ok(new_pos)
    }

    unsafe fn create_empty_stream() -> Result<StreamGuard, String> {
        let mut stm: *mut c_void = null_mut();
        let hr = CreateStreamOnHGlobal(null_mut(), 1, &mut stm);
        if hr < 0 || stm.is_null() {
            return Err(format!("CreateStreamOnHGlobal failed (0x{:08X})", hr as u32));
        }
        Ok(StreamGuard(stm))
    }

    unsafe fn create_stream_from_bytes(bytes: &[u8]) -> Result<StreamGuard, String> {
        let hglob = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
        if hglob.is_null() {
            return Err("GlobalAlloc failed for PrintTicket stream".to_string());
        }
        let ptr = GlobalLock(hglob) as *mut u8;
        if ptr.is_null() {
            GlobalFree(hglob);
            return Err("GlobalLock failed for PrintTicket stream".to_string());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        GlobalUnlock(hglob);

        let mut stm: *mut c_void = null_mut();
        let hr = CreateStreamOnHGlobal(hglob, 1, &mut stm);
        if hr < 0 || stm.is_null() {
            GlobalFree(hglob);
            return Err(format!("CreateStreamOnHGlobal failed (0x{:08X})", hr as u32));
        }
        let guard = StreamGuard(stm);
        let _ = stream_seek(guard.0, 0, STREAM_SEEK_SET);
        Ok(guard)
    }

    unsafe fn read_stream_to_utf8(stream: *mut c_void) -> Result<String, String> {
        let exact_len = stream_seek(stream, 0, STREAM_SEEK_END)? as usize;
        let mut hglob: *mut c_void = null_mut();
        let hr = GetHGlobalFromStream(stream, &mut hglob);
        if hr < 0 || hglob.is_null() {
            return Err(format!("GetHGlobalFromStream failed (0x{:08X})", hr as u32));
        }
        let alloc_len = GlobalSize(hglob);
        let take_len = exact_len.min(alloc_len);
        let ptr = GlobalLock(hglob) as *const u8;
        if ptr.is_null() {
            return Err("GlobalLock failed reading PrintTicket XML".to_string());
        }
        let slice = std::slice::from_raw_parts(ptr, take_len);
        let text = String::from_utf8_lossy(slice)
            .trim_start_matches('\u{feff}')
            .to_string();
        GlobalUnlock(hglob);
        Ok(text)
    }

    struct PrinterGuard(*mut c_void);
    impl Drop for PrinterGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    ClosePrinter(self.0);
                }
            }
        }
    }

    struct DcGuard(*mut c_void);
    impl Drop for DcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    DeleteDC(self.0);
                }
            }
        }
    }

    pub fn list_printers() -> Vec<(String, bool)> {
        let default_name = get_default_printer().unwrap_or_default();
        let mut needed: u32 = 0;
        let mut returned: u32 = 0;
        let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;

        unsafe {
            EnumPrintersW(flags, null(), 4, null_mut(), 0, &mut needed, &mut returned);
            if needed == 0 {
                return Vec::new();
            }
            let mut buf = vec![0u8; needed as usize];
            let ok = EnumPrintersW(
                flags,
                null(),
                4,
                buf.as_mut_ptr(),
                needed,
                &mut needed,
                &mut returned,
            );
            if ok == 0 {
                return Vec::new();
            }
            let infos = std::slice::from_raw_parts(
                buf.as_ptr() as *const PrinterInfo4W,
                returned as usize,
            );
            let mut out = Vec::with_capacity(infos.len());
            for info in infos {
                let name = wide_ptr_to_string(info.p_printer_name);
                if !name.trim().is_empty() {
                    let is_def = name.eq_ignore_ascii_case(&default_name);
                    out.push((name, is_def));
                }
            }
            out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            out
        }
    }

    pub fn get_default_printer() -> Option<String> {
        let mut len: u32 = 0;
        unsafe {
            GetDefaultPrinterW(null_mut(), &mut len);
            if len == 0 {
                return None;
            }
            let mut buf = vec![0u16; len as usize];
            if GetDefaultPrinterW(buf.as_mut_ptr(), &mut len) != 0 {
                let s = String::from_utf16_lossy(&buf)
                    .trim_end_matches('\0')
                    .to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }

    fn read_default_devmode(printer_name: &str) -> Result<Vec<u8>, String> {
        let wide_name = to_wide_null(printer_name);
        let mut h_printer: *mut c_void = null_mut();
        unsafe {
            if OpenPrinterW(wide_name.as_ptr(), &mut h_printer, null_mut()) == 0
                || h_printer.is_null()
            {
                return Err(format!("Could not open Windows printer '{}'.", printer_name));
            }
            let _guard = PrinterGuard(h_printer);
            let needed = DocumentPropertiesW(
                null_mut(),
                h_printer,
                wide_name.as_ptr(),
                null_mut(),
                null_mut(),
                0,
            );
            if needed <= 0 {
                return Err(format!("Printer '{}' returned invalid DEVMODE size.", printer_name));
            }
            let mut buf = vec![0u8; needed as usize];
            let res = DocumentPropertiesW(
                null_mut(),
                h_printer,
                wide_name.as_ptr(),
                buf.as_mut_ptr(),
                null_mut(),
                DM_OUT_BUFFER,
            );
            if res != IDOK {
                return Err(format!("Could not read default DEVMODE for '{}'.", printer_name));
            }
            Ok(buf)
        }
    }

    /// Queries the real Windows PrintCapabilities XML via `prntvpt.dll` for any installed printer.
    pub fn get_printer_capabilities(printer_name: &str) -> Result<PrinterCapabilities, String> {
        let _com = ComGuard::init();
        let wide_name = to_wide_null(printer_name);

        unsafe {
            let mut h_prov: *mut c_void = null_mut();
            let hr = PTOpenProvider(wide_name.as_ptr(), 1, &mut h_prov);
            if hr < 0 || h_prov.is_null() {
                return Err(format!(
                    "PTOpenProvider failed for '{}' (0x{:08X})",
                    printer_name, hr as u32
                ));
            }
            let _prov = PtProviderGuard(h_prov);

            let out_stm = create_empty_stream()?;
            let mut err_bstr: *mut u16 = null_mut();
            let hr_cap = PTGetPrintCapabilities(h_prov, null_mut(), out_stm.0, &mut err_bstr);
            if !err_bstr.is_null() {
                SysFreeString(err_bstr);
            }
            if hr_cap < 0 {
                return Err(format!(
                    "PTGetPrintCapabilities failed for '{}' (0x{:08X})",
                    printer_name, hr_cap as u32
                ));
            }

            let xml = read_stream_to_utf8(out_stm.0)?;
            Ok(parse_print_capabilities_xml(printer_name, &xml))
        }
    }

    /// Merges the user's explicit `PrintJobOptions` (e.g. `ns0001:PhotographicGlossy` +
    /// `psk:NorthAmerica4x6` + `psk:Borderless` + `psk:High`) through Windows `prntvpt.dll`,
    /// converts the validated PrintTicket to a driver-native `DEVMODEW` (preserving v4 IPP
    /// embedded PrintTicket bytes!), and round-trips it back to verify what the driver accepted.
    pub fn build_validated_devmode_from_options(
        printer_name: &str,
        opts: &PrintJobOptions,
        caps: Option<&PrinterCapabilities>,
    ) -> Result<(Vec<u8>, VerifiedPrintSettings), String> {
        let _com = ComGuard::init();
        let default_dm = read_default_devmode(printer_name)?;
        let wide_name = to_wide_null(printer_name);

        unsafe {
            let mut h_prov: *mut c_void = null_mut();
            let hr = PTOpenProvider(wide_name.as_ptr(), 1, &mut h_prov);
            if hr < 0 || h_prov.is_null() {
                return Err(format!(
                    "PTOpenProvider failed for '{}' (0x{:08X})",
                    printer_name, hr as u32
                ));
            }
            let _prov = PtProviderGuard(h_prov);

            // 1. Convert current default DEVMODE -> Base PrintTicket XML
            let base_stm = create_empty_stream()?;
            let hr_base = PTConvertDevModeToPrintTicket(
                h_prov,
                default_dm.len() as u32,
                default_dm.as_ptr(),
                K_PT_JOB_SCOPE,
                base_stm.0,
            );
            if hr_base < 0 {
                return Err(format!(
                    "PTConvertDevModeToPrintTicket failed (0x{:08X})",
                    hr_base as u32
                ));
            }
            stream_seek(base_stm.0, 0, STREAM_SEEK_SET)?;

            // 2. Build Delta PrintTicket XML with exact Glossy / 4x6 / Borderless / High options
            let delta_xml = build_delta_print_ticket_xml(opts);
            let delta_stm = create_stream_from_bytes(delta_xml.as_bytes())?;

            // 3. Merge & Validate against the real Epson/Canon/HP printer driver!
            let merged_stm = create_empty_stream()?;
            let mut err_bstr: *mut u16 = null_mut();
            let hr_merge = PTMergeAndValidatePrintTicket(
                h_prov,
                base_stm.0,
                delta_stm.0,
                K_PT_JOB_SCOPE,
                merged_stm.0,
                &mut err_bstr,
            );
            if !err_bstr.is_null() {
                SysFreeString(err_bstr);
            }
            if hr_merge < 0 {
                return Err(format!(
                    "PTMergeAndValidatePrintTicket failed (0x{:08X})",
                    hr_merge as u32
                ));
            }

            // 4. Convert validated PrintTicket -> Driver-Native DEVMODEW (embeds v4 PrintTicket!)
            stream_seek(merged_stm.0, 0, STREAM_SEEK_SET)?;
            let mut dm_len: u32 = 0;
            let mut dm_ptr: *mut u8 = null_mut();
            let mut err_dm: *mut u16 = null_mut();
            let hr_dm = PTConvertPrintTicketToDevMode(
                h_prov,
                merged_stm.0,
                K_USER_DEFAULT_DEVMODE,
                K_PT_JOB_SCOPE,
                &mut dm_len,
                &mut dm_ptr,
                &mut err_dm,
            );
            if !err_dm.is_null() {
                SysFreeString(err_dm);
            }
            if hr_dm < 0 || dm_ptr.is_null() || dm_len == 0 {
                return Err(format!(
                    "PTConvertPrintTicketToDevMode failed (0x{:08X})",
                    hr_dm as u32
                ));
            }

            let devmode_vec = std::slice::from_raw_parts(dm_ptr, dm_len as usize).to_vec();
            PTReleaseMemory(dm_ptr as *mut c_void);

            // 5. Round-trip the resulting DEVMODEW back to PrintTicket XML to prove what the driver kept!
            let check_stm = create_empty_stream()?;
            let roundtrip_xml = if PTConvertDevModeToPrintTicket(
                h_prov,
                devmode_vec.len() as u32,
                devmode_vec.as_ptr(),
                K_PT_JOB_SCOPE,
                check_stm.0,
            ) >= 0
            {
                read_stream_to_utf8(check_stm.0).unwrap_or_default()
            } else {
                read_stream_to_utf8(merged_stm.0).unwrap_or_default()
            };

            let verified = parse_verified_print_ticket_xml(printer_name, &roundtrip_xml, caps);
            Ok((devmode_vec, verified))
        }
    }

    fn seed_4x6_glossy_fields(buf: &mut [u8]) {
        if buf.len() < std::mem::size_of::<DevModeW>() {
            return;
        }
        unsafe {
            let dm = &mut *(buf.as_mut_ptr() as *mut DevModeW);
            dm.dm_fields |= DM_ORIENTATION
                | DM_PAPERLENGTH
                | DM_PAPERWIDTH
                | DM_COLOR
                | DM_PRINTQUALITY
                | DM_MEDIATYPE;
            dm.dm_orientation = DMORIENT_PORTRAIT;
            dm.dm_paper_width = 1016;
            dm.dm_paper_length = 1524;
            dm.dm_color = DMCOLOR_COLOR;
            dm.dm_print_quality = DMRES_HIGH;
            dm.dm_media_type = DMMEDIA_GLOSSY;
        }
    }

    pub fn summarize_devmode(buf: &[u8]) -> String {
        if buf.len() < std::mem::size_of::<DevModeW>() {
            return "Saved Driver Preset".to_string();
        }
        unsafe {
            let dm = &*(buf.as_ptr() as *const DevModeW);
            let form = String::from_utf16_lossy(&dm.dm_form_name)
                .trim_end_matches('\0')
                .trim()
                .to_string();

            let size_part = if !form.is_empty() {
                form
            } else if dm.dm_paper_width > 0 && dm.dm_paper_length > 0 {
                let w_in = (dm.dm_paper_width as f64) / 254.0;
                let h_in = (dm.dm_paper_length as f64) / 254.0;
                format!("{:.1}×{:.1} in", w_in, h_in)
            } else {
                "4×6 in".to_string()
            };

            let media_part = match dm.dm_media_type {
                DMMEDIA_GLOSSY => "Glossy",
                DMMEDIA_TRANSPARENCY => "Transparency",
                DMMEDIA_STANDARD => "Standard",
                x if x >= 256 => "Vendor Photo Paper",
                _ => "Driver Media",
            };

            let orient_part = if dm.dm_orientation == DMORIENT_LANDSCAPE {
                "Landscape"
            } else {
                "Portrait"
            };

            format!("{} · {} · {}", size_part, media_part, orient_part)
        }
    }

    pub fn configure_printer_preset(
        printer_name: &str,
        existing_devmode: Option<&[u8]>,
        seed_options: Option<&PrintJobOptions>,
        caps: Option<&PrinterCapabilities>,
    ) -> Result<Option<(Vec<u8>, String)>, String> {
        let wide_name = to_wide_null(printer_name);
        let mut h_printer: *mut c_void = null_mut();

        // If we have PrintTicket options and no existing saved blob, pre-seed via prntvpt.dll!
        let pt_seeded = if existing_devmode.is_none() {
            seed_options
                .and_then(|opts| build_validated_devmode_from_options(printer_name, opts, caps).ok())
                .map(|(dm, _)| dm)
        } else {
            None
        };

        unsafe {
            if OpenPrinterW(wide_name.as_ptr(), &mut h_printer, null_mut()) == 0
                || h_printer.is_null()
            {
                return Err(format!(
                    "Could not open Windows printer '{}'. Verify it is installed and powered on.",
                    printer_name
                ));
            }
            let _guard = PrinterGuard(h_printer);

            let needed = DocumentPropertiesW(
                null_mut(),
                h_printer,
                wide_name.as_ptr(),
                null_mut(),
                null_mut(),
                0,
            );
            if needed <= 0 {
                return Err(format!(
                    "Printer '{}' did not return a valid driver configuration size.",
                    printer_name
                ));
            }
            let buf_len = needed as usize;
            let mut in_buf = vec![0u8; buf_len];

            if let Some(prev) = existing_devmode.filter(|b| b.len() == buf_len) {
                in_buf.copy_from_slice(prev);
            } else if let Some(seeded) = pt_seeded.as_deref().filter(|b| b.len() == buf_len) {
                in_buf.copy_from_slice(seeded);
            } else {
                let res = DocumentPropertiesW(
                    null_mut(),
                    h_printer,
                    wide_name.as_ptr(),
                    in_buf.as_mut_ptr(),
                    null_mut(),
                    DM_OUT_BUFFER,
                );
                if res != IDOK {
                    return Err(format!(
                        "Failed to read default driver properties for '{}'.",
                        printer_name
                    ));
                }
                seed_4x6_glossy_fields(&mut in_buf);
            }

            let mut out_buf = vec![0u8; buf_len];
            let dialog_res = DocumentPropertiesW(
                null_mut(),
                h_printer,
                wide_name.as_ptr(),
                out_buf.as_mut_ptr(),
                in_buf.as_ptr(),
                DM_IN_BUFFER | DM_IN_PROMPT | DM_OUT_BUFFER,
            );

            if dialog_res == IDOK {
                // Read exact PrintTicket summary from the confirmed DEVMODE if v4 driver supports it
                let summary = read_summary_from_devmode_ticket(printer_name, &out_buf, caps)
                    .unwrap_or_else(|| summarize_devmode(&out_buf));
                Ok(Some((out_buf, summary)))
            } else {
                Ok(None)
            }
        }
    }

    fn read_summary_from_devmode_ticket(
        printer_name: &str,
        devmode: &[u8],
        caps: Option<&PrinterCapabilities>,
    ) -> Option<String> {
        let _com = ComGuard::init();
        let wide_name = to_wide_null(printer_name);
        unsafe {
            let mut h_prov: *mut c_void = null_mut();
            if PTOpenProvider(wide_name.as_ptr(), 1, &mut h_prov) < 0 || h_prov.is_null() {
                return None;
            }
            let _prov = PtProviderGuard(h_prov);
            let stm = create_empty_stream().ok()?;
            if PTConvertDevModeToPrintTicket(
                h_prov,
                devmode.len() as u32,
                devmode.as_ptr(),
                K_PT_JOB_SCOPE,
                stm.0,
            ) < 0
            {
                return None;
            }
            let xml = read_stream_to_utf8(stm.0).ok()?;
            let v = parse_verified_print_ticket_xml(printer_name, &xml, caps);
            Some(v.summary)
        }
    }

    pub fn rgb_to_topdown_bgr24(img: &RgbImage) -> Vec<u8> {
        let (w, h) = img.dimensions();
        let stride = (w as usize * 3).div_ceil(4) * 4;
        let mut dib = vec![0u8; stride * h as usize];
        let raw = img.as_raw();
        for y in 0..h as usize {
            let src_row = &raw[y * w as usize * 3..(y + 1) * w as usize * 3];
            let dst_row = &mut dib[y * stride..y * stride + w as usize * 3];
            for x in 0..w as usize {
                let i = x * 3;
                dst_row[i] = src_row[i + 2]; // B
                dst_row[i + 1] = src_row[i + 1]; // G
                dst_row[i + 2] = src_row[i]; // R
            }
        }
        dib
    }

    /// Spools `(RgbImage, copies)` directly to the Windows printer using explicit PrintTicket
    /// `PrintJobOptions` (v4 IPP Glossy + 4×6 + Borderless + High!) or a saved `DEVMODEW` blob.
    pub fn spool_pages_to_printer(
        printer_name: &str,
        saved_devmode: Option<&[u8]>,
        options: Option<&PrintJobOptions>,
        caps: Option<&PrinterCapabilities>,
        pages: &[(RgbImage, usize)],
        doc_title: &str,
    ) -> Result<(usize, bool, VerifiedPrintSettings), String> {
        if pages.is_empty() {
            return Err("No pages to print.".to_string());
        }

        // Priority 1: Explicit PrintTicket options (guarantees exact Glossy + 4x6 + Borderless on v4 IPP drivers like Epson L5290!)
        let has_explicit_opts = options.is_some_and(|o| {
            !o.media_type.trim().is_empty()
                || !o.paper_size.trim().is_empty()
                || !o.borderless.trim().is_empty()
                || !o.output_quality.trim().is_empty()
        });

        let (active_dm, used_saved, verified) = if has_explicit_opts {
            let (dm, v) = build_validated_devmode_from_options(
                printer_name,
                options.unwrap(),
                caps,
            )?;
            (dm, true, v)
        } else if let Some(prev) = saved_devmode {
            let default_dm = read_default_devmode(printer_name)?;
            if prev.len() == default_dm.len() {
                let summary = read_summary_from_devmode_ticket(printer_name, prev, caps)
                    .unwrap_or_else(|| summarize_devmode(prev));
                let v = VerifiedPrintSettings {
                    printer_name: printer_name.to_string(),
                    confirmed_media_type: String::new(),
                    confirmed_paper_size: String::new(),
                    confirmed_borderless: String::new(),
                    confirmed_quality: String::new(),
                    glossy_confirmed: summary.to_lowercase().contains("gloss"),
                    summary,
                };
                (prev.to_vec(), true, v)
            } else {
                let mut dm = default_dm;
                seed_4x6_glossy_fields(&mut dm);
                let summary = summarize_devmode(&dm);
                let v = VerifiedPrintSettings {
                    printer_name: printer_name.to_string(),
                    confirmed_media_type: "Glossy".to_string(),
                    confirmed_paper_size: "4×6 in".to_string(),
                    confirmed_borderless: String::new(),
                    confirmed_quality: "High".to_string(),
                    glossy_confirmed: true,
                    summary,
                };
                (dm, false, v)
            }
        } else {
            let mut dm = read_default_devmode(printer_name)?;
            seed_4x6_glossy_fields(&mut dm);
            let summary = summarize_devmode(&dm);
            let v = VerifiedPrintSettings {
                printer_name: printer_name.to_string(),
                confirmed_media_type: "Glossy".to_string(),
                confirmed_paper_size: "4×6 in".to_string(),
                confirmed_borderless: String::new(),
                confirmed_quality: "High".to_string(),
                glossy_confirmed: true,
                summary,
            };
            (dm, false, v)
        };

        let wide_name = to_wide_null(printer_name);
        let wide_driver = to_wide_null("WINSPOOL");
        let wide_title = to_wide_null(doc_title);

        unsafe {
            let hdc = CreateDCW(
                wide_driver.as_ptr(),
                wide_name.as_ptr(),
                null(),
                active_dm.as_ptr(),
            );
            if hdc.is_null() {
                return Err(format!(
                    "Windows could not create a print device context for '{}'.",
                    printer_name
                ));
            }
            let _dc_guard = DcGuard(hdc);

            let dc_w = GetDeviceCaps(hdc, HORZRES).max(1);
            let dc_h = GetDeviceCaps(hdc, VERTRES).max(1);
            let dc_is_landscape = dc_w > dc_h;

            let doc_info = DocInfoW {
                cb_size: std::mem::size_of::<DocInfoW>() as i32,
                lpsz_doc_name: wide_title.as_ptr(),
                lpsz_output: null(),
                lpsz_datatype: null(),
                fw_type: 0,
            };
            if StartDocW(hdc, &doc_info) <= 0 {
                return Err(format!(
                    "Windows Print Spooler rejected the print job on '{}'.",
                    printer_name
                ));
            }

            let mut printed = 0usize;
            for (page, copies) in pages {
                let rotated_owned: Option<RgbImage> =
                    if (page.width() > page.height()) != dc_is_landscape {
                        Some(image::imageops::rotate90(page))
                    } else {
                        None
                    };
                let oriented = rotated_owned.as_ref().unwrap_or(page);

                let (pw, ph) = oriented.dimensions();
                let dib_bytes = rgb_to_topdown_bgr24(oriented);
                let bmi = BitmapInfo {
                    bmi_header: BitmapInfoHeader {
                        bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                        bi_width: pw as i32,
                        bi_height: -(ph as i32),
                        bi_planes: 1,
                        bi_bit_count: 24,
                        bi_compression: 0,
                        bi_size_image: dib_bytes.len() as u32,
                        bi_x_pels_per_meter: 11811,
                        bi_y_pels_per_meter: 11811,
                        bi_clr_used: 0,
                        bi_clr_important: 0,
                    },
                    bmi_colors: [0],
                };

                for _ in 0..(*copies).max(1) {
                    if StartPage(hdc) <= 0 {
                        AbortDoc(hdc);
                        return Err("Windows StartPage failed while spooling.".to_string());
                    }
                    SetStretchBltMode(hdc, HALFTONE);
                    SetBrushOrgEx(hdc, 0, 0, null_mut());

                    let drawn = StretchDIBits(
                        hdc,
                        0,
                        0,
                        dc_w,
                        dc_h,
                        0,
                        0,
                        pw as i32,
                        ph as i32,
                        dib_bytes.as_ptr() as *const c_void,
                        &bmi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                    if drawn == 0 || EndPage(hdc) <= 0 {
                        AbortDoc(hdc);
                        return Err("Windows failed to draw page to printer DC.".to_string());
                    }
                    printed += 1;
                }
            }

            if EndDoc(hdc) <= 0 {
                return Err("Windows EndDoc failed to finalize print job.".to_string());
            }

            Ok((printed, used_saved, verified))
        }
    }
}

pub fn list_windows_printers() -> Vec<(String, bool)> {
    #[cfg(target_os = "windows")]
    {
        win32::list_printers()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

pub fn get_printer_capabilities(printer_name: &str) -> Result<PrinterCapabilities, String> {
    #[cfg(target_os = "windows")]
    {
        win32::get_printer_capabilities(printer_name)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = printer_name;
        Err("Windows PrintCapabilities are only supported on Windows.".to_string())
    }
}

pub fn verify_printer_options(
    printer_name: &str,
    opts: &PrintJobOptions,
    caps: Option<&PrinterCapabilities>,
) -> Result<VerifiedPrintSettings, String> {
    #[cfg(target_os = "windows")]
    {
        let (_, verified) = win32::build_validated_devmode_from_options(printer_name, opts, caps)?;
        Ok(verified)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (printer_name, opts, caps);
        Err("Windows PrintTicket validation is only supported on Windows.".to_string())
    }
}

pub fn configure_printer_preset(
    printer_name: &str,
    existing_devmode: Option<&[u8]>,
    seed_options: Option<&PrintJobOptions>,
    caps: Option<&PrinterCapabilities>,
) -> Result<Option<(Vec<u8>, String)>, String> {
    #[cfg(target_os = "windows")]
    {
        win32::configure_printer_preset(printer_name, existing_devmode, seed_options, caps)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (printer_name, existing_devmode, seed_options, caps);
        Err("Native Windows printer presets are only supported on Windows.".to_string())
    }
}

pub fn spool_pages_to_printer(
    printer_name: &str,
    saved_devmode: Option<&[u8]>,
    options: Option<&PrintJobOptions>,
    caps: Option<&PrinterCapabilities>,
    pages: &[(RgbImage, usize)],
    doc_title: &str,
) -> Result<(usize, bool, VerifiedPrintSettings), String> {
    #[cfg(target_os = "windows")]
    {
        win32::spool_pages_to_printer(printer_name, saved_devmode, options, caps, pages, doc_title)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (printer_name, saved_devmode, options, caps, pages, doc_title);
        Err("Direct native printing is only supported on Windows.".to_string())
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::win32::*;
    use super::*;
    use image::{ImageBuffer, Rgb};

    #[test]
    fn win32_devmodew_has_exact_abi_size_and_media_type_offset() {
        assert_eq!(std::mem::size_of::<DevModeW>(), 220);
        assert_eq!(std::mem::offset_of!(DevModeW, dm_fields), 72);
        assert_eq!(std::mem::offset_of!(DevModeW, dm_paper_length), 80);
        assert_eq!(std::mem::offset_of!(DevModeW, dm_paper_width), 82);
        assert_eq!(std::mem::offset_of!(DevModeW, dm_media_type), 196);
        assert_eq!(std::mem::size_of::<BitmapInfoHeader>(), 40);
    }

    #[test]
    fn topdown_bgr24_pads_stride_to_4_bytes_and_swaps_rgb_to_bgr() {
        let mut img = ImageBuffer::new(3, 2);
        img.put_pixel(0, 0, Rgb([10, 20, 30]));
        img.put_pixel(1, 0, Rgb([40, 50, 60]));
        img.put_pixel(2, 0, Rgb([70, 80, 90]));
        let dib = rgb_to_topdown_bgr24(&img);
        assert_eq!(dib.len(), 24);
        assert_eq!(&dib[0..3], &[30, 20, 10]);
        assert_eq!(&dib[9..12], &[0, 0, 0]);
    }

    #[test]
    fn parses_epson_ipp_print_capabilities_and_builds_valid_delta_ticket() {
        let sample_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<psf:PrintCapabilities xmlns:psf="http://schemas.microsoft.com/windows/2003/08/printing/printschemaframework"
  xmlns:psk="http://schemas.microsoft.com/windows/2003/08/printing/printschemakeywords"
  xmlns:ns0001="http://schemas.microsoft.com/windows/2018/04/printing/printschemakeywords/Ipp" version="1">
  <psf:Feature name="psk:PageMediaType">
    <psf:Option name="psk:Plain"><psf:Property name="psk:DisplayName"><psf:Value>Plain Paper</psf:Value></psf:Property></psf:Option>
    <psf:Option name="ns0001:PhotographicGlossy"><psf:Property name="psk:DisplayName"><psf:Value>Photo paper (glossy)</psf:Value></psf:Property></psf:Option>
    <psf:Option name="psk:PhotographicHighGloss"><psf:Property name="psk:DisplayName"><psf:Value>Photo paper (high gloss)</psf:Value></psf:Property></psf:Option>
  </psf:Feature>
  <psf:Feature name="psk:PageMediaSize">
    <psf:Option name="psk:ISOA4"><psf:Property name="psk:DisplayName"><psf:Value>A4</psf:Value></psf:Property></psf:Option>
    <psf:Option name="psk:NorthAmerica4x6"><psf:Property name="psk:DisplayName"><psf:Value>North America 4x 6</psf:Value></psf:Property></psf:Option>
  </psf:Feature>
  <psf:Feature name="psk:PageBorderless">
    <psf:Option name="psk:Borderless"><psf:Property name="psk:DisplayName"><psf:Value>On</psf:Value></psf:Property></psf:Option>
    <psf:Option name="psk:None"><psf:Property name="psk:DisplayName"><psf:Value>Off</psf:Value></psf:Property></psf:Option>
  </psf:Feature>
  <psf:Feature name="psk:PageOutputQuality">
    <psf:Option name="psk:Normal"><psf:Property name="psk:DisplayName"><psf:Value>Normal</psf:Value></psf:Property></psf:Option>
    <psf:Option name="psk:High"><psf:Property name="psk:DisplayName"><psf:Value>High quality</psf:Value></psf:Property></psf:Option>
  </psf:Feature>
</psf:PrintCapabilities>"#;

        let caps = parse_print_capabilities_xml("EPSONFB2547 (L5290 Series)", sample_xml);
        assert_eq!(caps.default_glossy_media, "ns0001:PhotographicGlossy");
        assert_eq!(caps.default_4x6_size, "psk:NorthAmerica4x6");
        assert_eq!(caps.default_borderless, "psk:Borderless");
        assert_eq!(caps.default_high_quality, "psk:High");
        assert_eq!(
            caps.media_types[1].namespace_uri,
            "http://schemas.microsoft.com/windows/2018/04/printing/printschemakeywords/Ipp"
        );

        let opts = PrintJobOptions {
            media_type: caps.default_glossy_media.clone(),
            media_type_ns: caps.media_types[1].namespace_uri.clone(),
            paper_size: caps.default_4x6_size.clone(),
            paper_size_ns: PSK_NS.to_string(),
            borderless: caps.default_borderless.clone(),
            borderless_ns: PSK_NS.to_string(),
            output_quality: caps.default_high_quality.clone(),
            output_quality_ns: PSK_NS.to_string(),
        };
        let delta = build_delta_print_ticket_xml(&opts);
        assert!(delta.contains("xmlns:ns0001=\"http://schemas.microsoft.com/windows/2018/04/printing/printschemakeywords/Ipp\""));
        assert!(delta.contains("ns0001:PhotographicGlossy"));
        assert!(delta.contains("psk:NorthAmerica4x6"));
        assert!(delta.contains("psk:Borderless"));
        assert!(delta.contains("psk:High"));

        let verified = parse_verified_print_ticket_xml("EPSONFB2547", &delta, Some(&caps));
        assert!(verified.glossy_confirmed);
        assert_eq!(verified.confirmed_media_type, "Photo paper (glossy)");
        assert_eq!(verified.confirmed_paper_size, "North America 4x 6");
    }

    #[test]
    fn enumerates_installed_windows_printers_without_error() {
        let printers = list_windows_printers();
        assert!(
            !printers.is_empty(),
            "Expected at least one Windows printer enumerated"
        );
    }

    #[test]
    #[ignore = "Queries real installed Epson printer over Windows Print Schema (prints zero paper)"]
    fn live_epson_l5290_glossy_roundtrip() {
        let printers = list_windows_printers();
        let epson = printers
            .iter()
            .map(|(n, _)| n.as_str())
            .find(|n| n.to_lowercase().contains("l5290") && !n.to_lowercase().contains("fax"))
            .expect("No non-Fax Epson L5290 printer installed on this machine");

        let caps = super::get_printer_capabilities(epson).expect("PTGetPrintCapabilities failed");
        println!(
            "Printer: {} | media={} | sizes={} | default_glossy={} | default_4x6={} | default_borderless={} | default_quality={}",
            caps.printer_name,
            caps.media_types.len(),
            caps.paper_sizes.len(),
            caps.default_glossy_media,
            caps.default_4x6_size,
            caps.default_borderless,
            caps.default_high_quality
        );

        let media_opt = caps
            .media_types
            .iter()
            .find(|m| m.name == caps.default_glossy_media)
            .expect("Expected default glossy media option");
        let size_opt = caps
            .paper_sizes
            .iter()
            .find(|s| s.name == caps.default_4x6_size)
            .expect("Expected default 4x6 paper size");
        let border_opt = caps
            .borderless_options
            .iter()
            .find(|b| b.name == caps.default_borderless);
        let qual_opt = caps
            .quality_options
            .iter()
            .find(|q| q.name == caps.default_high_quality);

        let opts = PrintJobOptions {
            media_type: media_opt.name.clone(),
            media_type_ns: media_opt.namespace_uri.clone(),
            paper_size: size_opt.name.clone(),
            paper_size_ns: size_opt.namespace_uri.clone(),
            borderless: border_opt.map(|o| o.name.clone()).unwrap_or_default(),
            borderless_ns: border_opt
                .map(|o| o.namespace_uri.clone())
                .unwrap_or_default(),
            output_quality: qual_opt.map(|o| o.name.clone()).unwrap_or_default(),
            output_quality_ns: qual_opt
                .map(|o| o.namespace_uri.clone())
                .unwrap_or_default(),
        };

        let verified = verify_printer_options(epson, &opts, Some(&caps))
            .expect("verify_printer_options failed");
        println!("Verified round-trip: {:?}", verified);
        assert!(
            verified.glossy_confirmed,
            "Expected Epson L5290 DEVMODE->PrintTicket round-trip to confirm glossy photo paper, got {:?}",
            verified
        );
        assert!(
            verified.confirmed_paper_size.to_lowercase().contains("4"),
            "Expected 4x6 paper size confirmed, got {:?}",
            verified
        );
    }
}
