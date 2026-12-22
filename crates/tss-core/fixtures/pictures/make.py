# Builds small pictures full of metadata.
from PIL import Image, ImageCms, PngImagePlugin
import struct,sys
out=sys.argv[1]
S='SECRET-PLACE'
def base(w=24,h=16):
    im=Image.new('RGB',(w,h))
    im.putdata([((x*10)%256,(y*15)%256,(x*y)%256) for y in range(h) for x in range(w)])
    return im
icc=ImageCms.ImageCmsProfile(ImageCms.createProfile('sRGB')).tobytes()
def exif(o):
    e=Image.Exif(); e[0x0112]=o; e[0x010F]=S; e[0x0110]=S
    e.get_ifd(0x8825).update({1:'N',2:(48.0,51.0,24.0),3:'E',4:(2.0,21.0,3.0),29:S})
    return e.tobytes()
xmp=('<x:xmpmeta>'+S+'</x:xmpmeta>').encode()
im=base()
im.save(out+'/turned.jpg',exif=exif(6),icc_profile=icc,comment=S.encode(),xmp=xmp,quality=90)
open(out+'/turned.jpg','ab').write(b'....ftypmp42'+S.encode())
im.save(out+'/progressive.jpg',progressive=True,comment=S.encode(),restart_marker_blocks=1)
im.convert('CMYK').save(out+'/cmyk.jpg',comment=S.encode())
p=PngImagePlugin.PngInfo(); p.add_text('Location',S); p.add_itxt('XML:com.adobe.xmp',xmp.decode()); 
im.save(out+'/turned.png',pnginfo=p,exif=exif(8),icc_profile=icc)
open(out+'/turned.png','ab').write(S.encode())
frames=[base(),base().transpose(Image.Transpose.FLIP_LEFT_RIGHT)]
frames[0].save(out+'/animated.png',save_all=True,append_images=frames[1:],duration=80,pnginfo=p)
im.save(out+'/turned.webp',lossless=True,exif=exif(3),icc_profile=icc,xmp=xmp)
im.save(out+'/simple.webp',quality=80)
frames[0].save(out+'/animated.webp',save_all=True,append_images=frames[1:],duration=80,lossless=True,exif=exif(1),xmp=xmp)
frames[0].quantize(16).save(out+'/animated.gif',save_all=True,append_images=[f.quantize(16) for f in frames[1:]],duration=80,loop=0,comment=S.encode())
g=open(out+'/animated.gif','rb').read()
i=g.index(b'\x21\xff\x0bNETSCAPE')
x=b'\x21\xff\x0bXMP DataXMP'+xmp+b'\x01'+bytes(range(255,-1,-1))+b'\x00'
open(out+'/animated.gif','wb').write(g[:i]+x+g[i:])
