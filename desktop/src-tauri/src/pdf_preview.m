#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ImageIO/ImageIO.h>

// Render a single page from already validated bytes. Never load a document URL
// or attach a PDF view with navigation, forms or launch actions.
size_t burim_pdf_page(const uint8_t *bytes, size_t length, uint32_t number,
                      uint8_t **output, uint32_t *count) {
    @autoreleasepool {
        CGDataProviderRef provider = CGDataProviderCreateWithData(NULL, bytes, length, NULL);
        if (!provider) return 0;
        CGPDFDocumentRef doc = CGPDFDocumentCreateWithProvider(provider);
        CGDataProviderRelease(provider);
        if (!doc) return 0;
        size_t size = 0;
        if (!CGPDFDocumentIsEncrypted(doc)) {
            *count = (uint32_t)CGPDFDocumentGetNumberOfPages(doc);
            // A replacement can be shorter than the page currently on screen.
            CGPDFPageRef page = number && *count ? CGPDFDocumentGetPage(doc, MIN(number, *count)) : NULL;
            if (page) {
                CGRect box = CGPDFPageGetBoxRect(page, kCGPDFCropBox);
                CGFloat w = box.size.width, h = box.size.height;
                if (CGPDFPageGetRotationAngle(page) % 180) {
                    CGFloat swap = w; w = h; h = swap;
                }
                CGFloat scale = MIN(2.0, 2800.0 / MAX(w,h));
                if (isfinite(w) && isfinite(h) && w > 0 && h > 0 && w*scale >= 1 && h*scale >= 1) {
                    CGRect dest = CGRectMake(0,0,ceil(w*scale),ceil(h*scale));
                    CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
                    CGContextRef ctx = CGBitmapContextCreate(NULL, dest.size.width, dest.size.height,
                        8, 0, rgb, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
                    CGColorSpaceRelease(rgb);
                    if (ctx) {
                        CGContextSetRGBFillColor(ctx,1,1,1,1);
                        CGContextFillRect(ctx,dest);
                        CGContextConcatCTM(ctx,CGPDFPageGetDrawingTransform(page,kCGPDFCropBox,dest,0,true));
                        CGContextDrawPDFPage(ctx,page);
                        CGImageRef image = CGBitmapContextCreateImage(ctx);
                        CGContextRelease(ctx);
                        if (image) {
                            NSMutableData *png = [NSMutableData data];
                            CGImageDestinationRef sink = CGImageDestinationCreateWithData(
                                (__bridge CFMutableDataRef)png, CFSTR("public.png"), 1, NULL);
                            if (sink) {
                                CGImageDestinationAddImage(sink,image,NULL);
                                if (CGImageDestinationFinalize(sink) && png.length) {
                                    *output = malloc(png.length);
                                    if (*output) {
                                        memcpy(*output,png.bytes,png.length);
                                        size = png.length;
                                    }
                                }
                                CFRelease(sink);
                            }
                            CGImageRelease(image);
                        }
                    }
                }
            }
        }
        CGPDFDocumentRelease(doc);
        return size;
    }
}
