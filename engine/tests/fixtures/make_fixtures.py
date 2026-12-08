#!/usr/bin/env python3
"""Writes the .docx fixtures the engine's tests read, in the XML shapes Word
writes: rsid attributes, w14 paragraph ids, mc:Ignorable namespaces, theme
fonts, proofing marks, complex fields. Standard library only.

    python3 make_fixtures.py

Zip timestamps are fixed, so regenerating gives the same bytes unless this
script changed.
"""

import os
import struct
import zipfile
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PKG = "http://schemas.openxmlformats.org/package/2006/relationships"
CT = "http://schemas.openxmlformats.org/package/2006/content-types"
DECL = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\r\n'

# The namespaces Word declares on every story part.
NS = (
    'xmlns:wpc="http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas" '
    'xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" '
    'xmlns:o="urn:schemas-microsoft-com:office:office" '
    f'xmlns:r="{R}" '
    'xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" '
    'xmlns:v="urn:schemas-microsoft-com:vml" '
    'xmlns:wp14="http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing" '
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" '
    'xmlns:w10="urn:schemas-microsoft-com:office:word" '
    f'xmlns:w="{W}" '
    'xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" '
    'xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup" '
    'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" '
    'mc:Ignorable="w14 wp14"'
)

T_DOC = "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
T_STYLES = "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"
T_SETTINGS = "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"
T_NUM = "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"
T_THEME = "application/vnd.openxmlformats-officedocument.theme+xml"
T_HDR = "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"
T_FTR = "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"
T_FONTS = "application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml"
T_WEB = "application/vnd.openxmlformats-officedocument.wordprocessingml.webSettings+xml"
T_CORE = "application/vnd.openxmlformats-package.core-properties+xml"
T_APP = "application/vnd.openxmlformats-officedocument.extended-properties+xml"
T_COMMENTS = "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"
T_FOOTNOTES = "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"


def png(w, h, rgb):
    """A small solid PNG."""
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))

    def chunk(kind, data):
        c = kind + data
        return struct.pack(">I", len(data)) + c + struct.pack(">I", zlib.crc32(c) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def write(name, parts):
    path = os.path.join(HERE, name)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for part, data in parts:
            info = zipfile.ZipInfo(part, date_time=(1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, data if isinstance(data, bytes) else data.encode("utf-8"))
    print("wrote", name)


def content_types(overrides, defaults=()):
    d = '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>'
    d += "".join(f'<Default Extension="{e}" ContentType="{t}"/>' for e, t in defaults)
    o = "".join(f'<Override PartName="/{p}" ContentType="{t}"/>' for p, t in overrides)
    return f'{DECL}<Types xmlns="{CT}">{d}{o}</Types>'


def rels(items):
    body = ""
    for rid, kind, target, *ext in items:
        mode = ' TargetMode="External"' if ext else ""
        body += f'<Relationship Id="{rid}" Type="{kind if kind.startswith("http") else R + "/" + kind}" Target="{target}"{mode}/>'
    return f'{DECL}<Relationships xmlns="{PKG}">{body}</Relationships>'


def package_rels(main="word/document.xml"):
    return rels([("rId3", "extended-properties", "docProps/app.xml"), ("rId2", "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties", "docProps/core.xml"), ("rId1", "officeDocument", main)])


CORE = f'{DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title></dc:title><dc:creator>Fixture</dc:creator><cp:revision>1</cp:revision><dcterms:created xsi:type="dcterms:W3CDTF">2026-01-01T00:00:00Z</dcterms:created><dcterms:modified xsi:type="dcterms:W3CDTF">2026-01-01T00:00:00Z</dcterms:modified></cp:coreProperties>'
APP = f'{DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><Template>Normal.dotm</Template><TotalTime>0</TotalTime><Pages>2</Pages><Words>120</Words><DocSecurity>0</DocSecurity><Lines>8</Lines><Paragraphs>12</Paragraphs><ScaleCrop>false</ScaleCrop><LinksUpToDate>false</LinksUpToDate><SharedDoc>false</SharedDoc><HyperlinksChanged>false</HyperlinksChanged><AppVersion>16.0000</AppVersion></Properties>'

THEME = f'{DECL}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office Theme"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="0E2841"/></a:dk2><a:lt2><a:srgbClr val="E8E8E8"/></a:lt2><a:accent1><a:srgbClr val="156082"/></a:accent1><a:accent2><a:srgbClr val="E97132"/></a:accent2><a:accent3><a:srgbClr val="196B24"/></a:accent3><a:accent4><a:srgbClr val="0F9ED5"/></a:accent4><a:accent5><a:srgbClr val="A02B93"/></a:accent5><a:accent6><a:srgbClr val="4EA72E"/></a:accent6><a:hlink><a:srgbClr val="467886"/></a:hlink><a:folHlink><a:srgbClr val="96607D"/></a:folHlink></a:clrScheme><a:fontScheme name="Office"><a:majorFont><a:latin typeface="Aptos Display" panose="02110004020202020204"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Aptos" panose="02110004020202020204"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="Office"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="25400"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>'

SETTINGS = f'{DECL}<w:settings xmlns:w="{W}" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="w14"><w:zoom w:percent="100"/><w:proofState w:spelling="clean" w:grammar="clean"/><w:defaultTabStop w:val="720"/><w:characterSpacingControl w:val="doNotCompress"/><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat><w:rsids><w:rsidRoot w:val="00A1B2C3"/><w:rsid w:val="00A1B2C3"/></w:rsids><w:themeFontLang w:val="en-US"/><w:decimalSymbol w:val="."/><w:listSeparator w:val=","/></w:settings>'

FONTS = f'{DECL}<w:fonts xmlns:w="{W}"><w:font w:name="Aptos"><w:charset w:val="00"/><w:family w:val="swiss"/><w:pitch w:val="variable"/></w:font><w:font w:name="Times New Roman"><w:panose1 w:val="02020603050405020304"/><w:charset w:val="00"/><w:family w:val="roman"/><w:pitch w:val="variable"/></w:font><w:font w:name="Symbol"><w:charset w:val="02"/><w:family w:val="roman"/><w:pitch w:val="variable"/></w:font></w:fonts>'
WEB = f'{DECL}<w:webSettings xmlns:w="{W}"><w:optimizeForBrowser/><w:allowPNG/></w:webSettings>'


def pstyle(sid, name, ppr="", rpr="", based="Normal", nxt="Normal", extra="", quick=True):
    b = f'<w:basedOn w:val="{based}"/>' if based else ""
    n = f'<w:next w:val="{nxt}"/>' if nxt else ""
    q = "<w:qFormat/>" if quick else "<w:unhideWhenUsed/>"
    return f'<w:style w:type="paragraph" w:styleId="{sid}"><w:name w:val="{name}"/>{b}{n}{extra}<w:uiPriority w:val="9"/>{q}{ppr}{rpr}</w:style>'


STYLES = (
    f'{DECL}<w:styles xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:r="{R}" xmlns:w="{W}" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14">'
    '<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:eastAsiaTheme="minorEastAsia" w:hAnsiTheme="minorHAnsi" w:cstheme="minorBidi"/><w:kern w:val="2"/><w:sz w:val="24"/><w:szCs w:val="24"/><w:lang w:val="en-US" w:eastAsia="en-US" w:bidi="ar-SA"/><w14:ligatures w14:val="standardContextual"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="278" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>'
    '<w:latentStyles w:defLockedState="0" w:defUIPriority="99" w:defSemiHidden="0" w:defUnhideWhenUsed="0" w:defQFormat="0" w:count="376"><w:lsdException w:name="Normal" w:uiPriority="0" w:qFormat="1"/></w:latentStyles>'
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>'
    + pstyle("Heading1", "heading 1", '<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="360" w:after="80"/><w:outlineLvl w:val="0"/></w:pPr>', '<w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia" w:hAnsiTheme="majorHAnsi" w:cstheme="majorBidi"/><w:color w:val="0F4761" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="40"/><w:szCs w:val="40"/></w:rPr>', extra='<w:link w:val="Heading1Char"/>')
    + pstyle("Heading2", "heading 2", '<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="160" w:after="80"/><w:outlineLvl w:val="1"/></w:pPr>', '<w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi"/><w:color w:val="0F4761" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr>')
    + pstyle("Title", "Title", '<w:pPr><w:spacing w:after="80" w:line="240" w:lineRule="auto"/><w:contextualSpacing/></w:pPr>', '<w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi"/><w:spacing w:val="-10"/><w:kern w:val="28"/><w:sz w:val="56"/><w:szCs w:val="56"/></w:rPr>')
    + pstyle("ListParagraph", "List Paragraph", '<w:pPr><w:ind w:left="720"/><w:contextualSpacing/></w:pPr>', nxt=None)
    + pstyle("Header", "header", '<w:pPr><w:tabs><w:tab w:val="center" w:pos="4680"/><w:tab w:val="right" w:pos="9360"/></w:tabs><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr>', quick=False)
    + pstyle("Footer", "footer", '<w:pPr><w:tabs><w:tab w:val="center" w:pos="4680"/><w:tab w:val="right" w:pos="9360"/></w:tabs><w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:jc w:val="center"/></w:pPr>', quick=False)
    + '<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/><w:unhideWhenUsed/></w:style>'
    '<w:style w:type="character" w:customStyle="1" w:styleId="Heading1Char"><w:name w:val="Heading 1 Char"/><w:basedOn w:val="DefaultParagraphFont"/><w:link w:val="Heading1"/><w:rPr><w:sz w:val="40"/></w:rPr></w:style>'
    '<w:style w:type="character" w:styleId="Strong"><w:name w:val="Strong"/><w:basedOn w:val="DefaultParagraphFont"/><w:qFormat/><w:rPr><w:b/><w:bCs/></w:rPr></w:style>'
    '<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:basedOn w:val="DefaultParagraphFont"/><w:uiPriority w:val="99"/><w:unhideWhenUsed/><w:rPr><w:color w:val="467886" w:themeColor="hyperlink"/><w:u w:val="single"/></w:rPr></w:style>'
    '<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>'
    '<w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:basedOn w:val="TableNormal"/><w:uiPriority w:val="39"/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:left w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:right w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="auto"/></w:tblBorders></w:tblPr></w:style>'
    '<w:style w:type="numbering" w:default="1" w:styleId="NoList"><w:name w:val="No List"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/></w:style>'
    "</w:styles>"
)


def lvl(i, fmt, text, left, font=None):
    rpr = f'<w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:hint="default"/></w:rPr>' if font else ""
    return f'<w:lvl w:ilvl="{i}" w:tplc="04090001"><w:start w:val="1"/><w:numFmt w:val="{fmt}"/><w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{left}" w:hanging="360"/></w:pPr>{rpr}</w:lvl>'


NUMBERING = (
    f'{DECL}<w:numbering xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:w="{W}" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14">'
    '<w:abstractNum w:abstractNumId="0" w15:restartNumberingAfterBreak="0" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"><w:nsid w:val="1A2B3C4D"/><w:multiLevelType w:val="hybridMultilevel"/><w:tmpl w:val="5E6F7A8B"/>'
    + lvl(0, "bullet", "", 720, "Symbol") + lvl(1, "bullet", "o", 1440, "Courier New") + lvl(2, "bullet", "", 2160, "Wingdings")
    + "</w:abstractNum>"
    '<w:abstractNum w:abstractNumId="1"><w:nsid w:val="2B3C4D5E"/><w:multiLevelType w:val="hybridMultilevel"/>'
    + lvl(0, "decimal", "%1.", 720) + lvl(1, "lowerLetter", "%2)", 1440) + lvl(2, "lowerRoman", "%1.%2.%3", 2160)
    + "</w:abstractNum>"
    '<w:num w:numId="1" w16cid:durableId="111" xmlns:w16cid="http://schemas.microsoft.com/office/word/2016/wordml/cid"><w:abstractNumId w:val="0"/></w:num>'
    '<w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>'
    '<w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride></w:num>'
    "</w:numbering>"
)

pid = [0x10000000]


def p(body="", ppr="", rsid="00A1B2C3"):
    pid[0] += 1
    return f'<w:p w14:paraId="{pid[0]:08X}" w14:textId="77777777" w:rsidR="{rsid}" w:rsidRDefault="{rsid}" w:rsidP="{rsid}">{ppr}{body}</w:p>'


def r(text, rpr=""):
    sp = ' xml:space="preserve"' if text != text.strip() else ""
    rp = f"<w:rPr>{rpr}</w:rPr>" if rpr else ""
    return f"<w:r>{rp}<w:t{sp}>{text}</w:t></w:r>"


def num(n, lvl=0, style="ListParagraph"):
    return f'<w:pPr><w:pStyle w:val="{style}"/><w:numPr><w:ilvl w:val="{lvl}"/><w:numId w:val="{n}"/></w:numPr></w:pPr>'


def inline_image(rid, cx, cy, n):
    return (
        f'<w:r><w:rPr><w:noProof/></w:rPr><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0" wp14:anchorId="1C2D3E{n:02X}" wp14:editId="4F5A6B{n:02X}">'
        f'<wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{n}" name="Picture {n}" descr="A coloured square"/>'
        '<wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" noChangeAspect="1"/></wp:cNvGraphicFramePr>'
        '<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">'
        f'<pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{n}" name="square.png"/><pic:cNvPicPr/></pic:nvPicPr>'
        f'<pic:blipFill><a:blip r:embed="{rid}"><a:extLst><a:ext uri="{{28A0092B-C50C-407E-A947-70E740481C1C}}"><a14:useLocalDpi xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" val="0"/></a:ext></a:extLst></a:blip><a:stretch><a:fillRect/></a:stretch></pic:blipFill>'
        f'<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>'
    )


def page_field():
    return '<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE   \\* MERGEFORMAT </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:rPr><w:noProof/></w:rPr><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>'


def sect(extra="", w=12240, h=15840, orient=""):
    o = f' w:orient="{orient}"' if orient else ""
    return f'<w:sectPr w:rsidR="00A1B2C3" w:rsidSect="00A1B2C3">{extra}<w:pgSz w:w="{w}" w:h="{h}"{o}/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/><w:cols w:space="720"/><w:docGrid w:linePitch="360"/></w:sectPr>'


def cell(text, width, shade="", span=1, bold=False):
    tcpr = f'<w:tcW w:w="{width}" w:type="dxa"/>'
    if span > 1:
        tcpr += f'<w:gridSpan w:val="{span}"/>'
    if shade:
        tcpr += f'<w:shd w:val="clear" w:color="auto" w:fill="{shade}"/>'
    return f"<w:tc><w:tcPr>{tcpr}</w:tcPr>{p(r(text, '<w:b/>' if bold else ''))}</w:tc>"


def story(root, body):
    return f"{DECL}<w:{root} {NS}>{body}</w:{root}>"


def rich():
    """Everything stage 1 edits: styles, lists, a table, an image, headers and footers, two sections."""
    body = (
        p(r("Quarterly garden report"), '<w:pPr><w:pStyle w:val="Title"/></w:pPr>')
        + p(r("Introduction"), '<w:pPr><w:pStyle w:val="Heading1"/></w:pPr>')
        + p(
            r("The tomatoes grew ")
            + r("remarkably", "<w:b/><w:bCs/>")
            + r(" well this year, ")
            + r("despite", "<w:i/><w:iCs/>")
            + '<w:proofErr w:type="spellStart"/>'
            + r(" the ")
            + '<w:proofErr w:type="spellEnd"/>'
            + r("rain", '<w:color w:val="C00000"/><w:u w:val="single"/>')
            + r(". See ")
            + '<w:hyperlink r:id="rId20" w:history="1">'
            + r("the seed catalogue", '<w:rStyle w:val="Hyperlink"/>')
            + "</w:hyperlink>"
            + r(" for varieties.")
        )
        + p('<w:bookmarkStart w:id="0" w:name="_Toc1"/>' + r("Bookmarked text in ") + r("Courier New", '<w:rFonts w:ascii="Courier New" w:hAnsi="Courier New"/><w:sz w:val="20"/>') + '<w:bookmarkEnd w:id="0"/>')
        + p(r("Planted beds"), '<w:pPr><w:pStyle w:val="Heading2"/></w:pPr>')
        + p(r("Tomatoes"), num(1))
        + p(r("Cherry"), num(1, 1))
        + p(r("Beans"), num(1))
        + p(r("Water daily"), num(2))
        + p(r("Weed weekly"), num(2))
        + p(r("Check slugs"), num(2, 1))
        + p(r("Harvest in August"), num(2))
        + p(r("Centred and highlighted", '<w:highlight w:val="yellow"/>'), '<w:pPr><w:jc w:val="center"/></w:pPr>')
        + '<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="0" w:type="auto"/><w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="1" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/></w:tblPr>'
        '<w:tblGrid><w:gridCol w:w="3120"/><w:gridCol w:w="3120"/><w:gridCol w:w="3120"/></w:tblGrid>'
        f'<w:tr w:rsidR="00A1B2C3" w14:paraId="2A000001" w14:textId="77777777">{cell("Crop", 3120, "D9E2F3", bold=True)}{cell("Planted", 3120, "D9E2F3", bold=True)}{cell("Yield", 3120, "D9E2F3", bold=True)}</w:tr>'
        f'<w:tr w:rsidR="00A1B2C3">{cell("Tomatoes", 3120)}{cell("April", 3120)}{cell("12 kg", 3120)}</w:tr>'
        f'<w:tr w:rsidR="00A1B2C3">{cell("Beans and peas together", 6240, span=2)}{cell("8 kg", 3120)}</w:tr>'
        "</w:tbl>"
        + p("")
        + p(r("An image follows: ") + inline_image("rId21", 952500, 714375, 1))
        + p(r("Page two starts with a break.") + '<w:r><w:br w:type="page"/></w:r>')
        + p(r("After the page break. Tabs\tand line") + "<w:r><w:br/></w:r>" + r("breaks."))
        + p(r("End of the portrait section."), '<w:pPr>' + sect('<w:headerReference w:type="default" r:id="rId22"/><w:footerReference w:type="default" r:id="rId23"/>') + "</w:pPr>")
        + p(r("A landscape section."), '<w:pPr><w:pStyle w:val="Heading1"/></w:pPr>')
        + p(r("Wide pages for wide tables."))
        + sect('<w:headerReference w:type="default" r:id="rId22"/><w:footerReference w:type="default" r:id="rId23"/>', 15840, 12240, "landscape")
    )
    header = story("hdr", p(r("Garden report") + "<w:r><w:tab/></w:r>" + r("Draft"), '<w:pPr><w:pStyle w:val="Header"/></w:pPr>'))
    footer = story("ftr", p(r("Page ") + page_field(), '<w:pPr><w:pStyle w:val="Footer"/></w:pPr>'))
    doc_rels = rels(
        [
            ("rId8", "fontTable", "fontTable.xml"),
            ("rId3", "settings", "settings.xml"),
            ("rId21", "image", "media/image1.png"),
            ("rId7", "numbering", "numbering.xml"),
            ("rId2", "styles", "styles.xml"),
            ("rId20", "hyperlink", "https://example.com/seeds?kind=tomato&amp;page=2", True),
            ("rId22", "header", "header1.xml"),
            ("rId23", "footer", "footer1.xml"),
            ("rId4", "webSettings", "webSettings.xml"),
            ("rId9", "theme", "theme/theme1.xml"),
        ]
    )
    parts = [
        ("[Content_Types].xml", content_types([("word/document.xml", T_DOC), ("word/numbering.xml", T_NUM), ("word/styles.xml", T_STYLES), ("word/settings.xml", T_SETTINGS), ("word/webSettings.xml", T_WEB), ("word/header1.xml", T_HDR), ("word/footer1.xml", T_FTR), ("word/fontTable.xml", T_FONTS), ("word/theme/theme1.xml", T_THEME), ("docProps/core.xml", T_CORE), ("docProps/app.xml", T_APP)], [("png", "image/png")])),
        ("_rels/.rels", package_rels()),
        ("word/document.xml", story("document", f"<w:body>{body}</w:body>")),
        ("word/_rels/document.xml.rels", doc_rels),
        ("word/numbering.xml", NUMBERING),
        ("word/styles.xml", STYLES),
        ("word/settings.xml", SETTINGS),
        ("word/webSettings.xml", WEB),
        ("word/header1.xml", header),
        ("word/footer1.xml", footer),
        ("word/media/image1.png", png(4, 3, (46, 139, 87))),
        ("word/theme/theme1.xml", THEME),
        ("word/fontTable.xml", FONTS),
        ("docProps/core.xml", CORE),
        ("docProps/app.xml", APP),
    ]
    write("rich.docx", parts)


def unsupported():
    """Features stage 1 shows but doesn't edit: they must survive edits around them."""
    anchor = (
        '<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="251659264" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">'
        '<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>3000000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>'
        '<wp:extent cx="476250" cy="476250"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapSquare wrapText="bothSides"/><wp:docPr id="7" name="Floating 7"/><wp:cNvGraphicFramePr/>'
        '<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="7" name="dot.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId30"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="476250" cy="476250"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>'
    )
    body = (
        p(r("Tracked: ") + '<w:ins w:id="1" w:author="Ana" w:date="2026-01-02T10:00:00Z">' + r("inserted words") + "</w:ins>" + r(" and ") + '<w:del w:id="2" w:author="Ana" w:date="2026-01-02T10:00:00Z"><w:r><w:delText>deleted words</w:delText></w:r></w:del>' + r("."))
        + p('<w:commentRangeStart w:id="0"/>' + r("Commented text") + '<w:commentRangeEnd w:id="0"/><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="0"/></w:r>' + r(" with a footnote") + '<w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="1"/></w:r>' + r("."))
        + '<w:sdt><w:sdtPr><w:id w:val="-1234567"/><w:placeholder><w:docPart w:val="DefaultPlaceholder_-1854013440"/></w:placeholder></w:sdtPr><w:sdtEndPr/><w:sdtContent>'
        + p(r("Inside a content control."))
        + "</w:sdtContent></w:sdt>"
        + p(r("A floating picture: ") + anchor + r(" and a simple field: ") + '<w:fldSimple w:instr=" DATE \\@ &quot;d MMMM yyyy&quot; "><w:r><w:t>2 January 2026</w:t></w:r></w:fldSimple>')
        + p(r("Editable paragraph at the end."))
        + sect()
    )
    comments = f'{DECL}<w:comments xmlns:w="{W}" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:comment w:id="0" w:author="Ana" w:date="2026-01-02T10:00:00Z" w:initials="A"><w:p w14:paraId="3B000001"><w:r><w:t>Check this.</w:t></w:r></w:p></w:comment></w:comments>'
    footnotes = f'{DECL}<w:footnotes xmlns:w="{W}"><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote><w:footnote w:id="1"><w:p><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> A footnote.</w:t></w:r></w:p></w:footnote></w:footnotes>'
    doc_rels = rels([("rId1", "styles", "styles.xml"), ("rId2", "settings", "settings.xml"), ("rId3", "comments", "comments.xml"), ("rId4", "footnotes", "footnotes.xml"), ("rId30", "image", "media/image1.png"), ("rId9", "theme", "theme/theme1.xml")])
    parts = [
        ("[Content_Types].xml", content_types([("word/document.xml", T_DOC), ("word/styles.xml", T_STYLES), ("word/settings.xml", T_SETTINGS), ("word/comments.xml", T_COMMENTS), ("word/footnotes.xml", T_FOOTNOTES), ("word/theme/theme1.xml", T_THEME), ("docProps/core.xml", T_CORE), ("docProps/app.xml", T_APP)], [("png", "image/png")])),
        ("_rels/.rels", package_rels()),
        ("word/document.xml", story("document", f"<w:body>{body}</w:body>")),
        ("word/_rels/document.xml.rels", doc_rels),
        ("word/styles.xml", STYLES),
        ("word/settings.xml", SETTINGS),
        ("word/comments.xml", comments),
        ("word/footnotes.xml", footnotes),
        ("word/media/image1.png", png(2, 2, (200, 30, 30))),
        ("word/theme/theme1.xml", THEME),
        ("docProps/core.xml", CORE),
        ("docProps/app.xml", APP),
    ]
    write("unsupported.docx", parts)


def renamed():
    """Unusual part names, a different namespace prefix and no styles or theme:
    import must follow relationships, not assume names."""
    ns = W
    body = f'<x:p><x:r><x:t>Found through relationships.</x:t></x:r></x:p><x:p><x:pPr><x:jc x:val="right"/></x:pPr><x:r><x:rPr><x:b/></x:rPr><x:t>Right and bold.</x:t></x:r></x:p><x:sectPr><x:pgSz x:w="11906" x:h="16838"/><x:pgMar x:top="1134" x:right="1134" x:bottom="1134" x:left="1134" x:header="709" x:footer="709" x:gutter="0"/></x:sectPr>'
    doc = f'{DECL}<x:document xmlns:x="{ns}" xmlns:r="{R}"><x:body>{body}</x:body></x:document>'
    parts = [
        ("[Content_Types].xml", content_types([("content/main-text.xml", T_DOC)])),
        ("_rels/.rels", rels([("R1", "officeDocument", "/content/main-text.xml")])),
        ("content/main-text.xml", doc),
    ]
    write("renamed.docx", parts)


if __name__ == "__main__":
    rich()
    unsupported()
    renamed()
