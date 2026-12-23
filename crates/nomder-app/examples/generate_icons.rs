//! Offline, deterministic icon asset generation. SVG is the sole design source.
//! This is a developer tool, not an application's rendering fallback.
use std::{fs,path::PathBuf};

const SVG:&[u8]=include_bytes!("../../../assets/nomder.svg");
const SIZES:[u32;6]=[256,128,64,48,32,16];

fn push16(out:&mut Vec<u8>,n:u16){out.extend_from_slice(&n.to_le_bytes());}
fn push32(out:&mut Vec<u8>,n:u32){out.extend_from_slice(&n.to_le_bytes());}
fn dib(size:u32,rgba:&[u8])->Vec<u8>{
    assert_eq!(rgba.len(),(size*size*4)as usize);
    let mask_stride=((size+31)/32)*4;
    let mut out=Vec::new();
    push32(&mut out,40);push32(&mut out,size);push32(&mut out,size*2);
    push16(&mut out,1);push16(&mut out,32);push32(&mut out,0);
    push32(&mut out,size*size*4); // XOR bitmap bytes
    for _ in 0..4{push32(&mut out,0);}
    for row in (0..size as usize).rev(){
        for p in rgba[row*size as usize*4..(row+1)*size as usize*4].chunks_exact(4){
            out.extend_from_slice(&[p[2],p[1],p[0],p[3]]);
        }
    }
    for row in (0..size as usize).rev(){
        let mut mask=vec![0u8;mask_stride as usize];
        for (x,p) in rgba[row*size as usize*4..(row+1)*size as usize*4].chunks_exact(4).enumerate(){
            if p[3]==0{mask[x/8]|=1<<(7-x%8);}
        }
        out.extend_from_slice(&mask);
    }
    out
}
fn generate()->(Vec<u8>,Vec<u8>){
    let mut images=Vec::new();let mut png=Vec::new();
    for size in SIZES{
        let (w,h,rgba)=rune::svg_rgba_with_options(SVG,&rune::SvgRasterOptions::new(size)).expect("rasterize canonical Nomder SVG");
        assert_eq!((w,h),(size,size));
        if size==256{
            png=rune::encode_png_rgba8(w,h,&rgba).expect("encode PNG");
            images.push(png.clone());
        }else{images.push(dib(size,&rgba));}
    }
    let mut ico=vec![0,0,1,0];push16(&mut ico,SIZES.len()as u16);
    let mut offset=6+16*SIZES.len()as u32;
    for (&size,data)in SIZES.iter().zip(&images){
        ico.extend_from_slice(&[if size==256{0}else{size as u8},if size==256{0}else{size as u8},0,0]);
        push16(&mut ico,1);push16(&mut ico,32);
        push32(&mut ico,data.len()as u32);push32(&mut ico,offset);
        offset+=data.len()as u32;
    }
    for data in images{ico.extend_from_slice(&data);}
    (png,ico)
}

fn main(){
    let assets=PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut args=std::env::args_os().skip(1);
    let cmd=args.next().and_then(|s|s.into_string().ok()).unwrap_or_else(||"--check".into());
    let dir=match cmd.as_str(){
        "--check"|"--write"=>{assert!(args.next().is_none());assets}
        "--out"=>{let p=PathBuf::from(args.next().expect("--out requires a directory"));assert!(args.next().is_none());p}
        _=>panic!("usage: generate_icons [--check | --write | --out DIR]"),
    };
    let (png,ico)=generate();
    for (file,bytes) in [("nomder.png",png),("nomder.ico",ico)]{
        let path=dir.join(file);
        if cmd=="--check"{assert!(fs::read(&path).expect("read generated asset")==bytes,"{file} is out of sync with nomder.svg");}
        else{fs::create_dir_all(&dir).expect("icon output directory");fs::write(&path,bytes).expect("write generated asset");}
    }
    println!("Canonical SVG: PNG and {} ICO sizes {}",SIZES.len(),if cmd=="--check"{"verified"}else{"generated"});
}
