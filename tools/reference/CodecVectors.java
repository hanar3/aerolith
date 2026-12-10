import java.lang.reflect.Method;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HexFormat;
import javax.xml.parsers.DocumentBuilderFactory;
import org.agrona.MutableDirectBuffer;
import org.agrona.concurrent.UnsafeBuffer;
import org.w3c.dom.Element;

class CodecVectors {
    public static void main(String[] args) throws Exception {
        var factory = DocumentBuilderFactory.newInstance();
        factory.setNamespaceAware(true);
        var parser = factory.newDocumentBuilder();
        for (String path : args) {
            var schema = parser.parse(Path.of(path).toFile()).getDocumentElement();
            String pkg = schema.getAttribute("package");
            Class<?> header = Class.forName(pkg + ".MessageHeaderEncoder");
            var templates = schema.getElementsByTagNameNS(schema.getNamespaceURI(), "message");
            for (int i = 0; i < templates.getLength(); i++) {
                var template = (Element) templates.item(i);
                Class<?> type = Class.forName(pkg + "." + template.getAttribute("name") + "Encoder");
                Object encoder = type.getConstructor().newInstance();
                byte[] bytes = new byte[4096];
                type.getMethod("wrapAndApplyHeader", MutableDirectBuffer.class, int.class, header)
                    .invoke(encoder, new UnsafeBuffer(bytes), 0, header.getConstructor().newInstance());

                var fixed = new ArrayList<String>();
                int variableIndex = 0;
                for (var node = template.getFirstChild(); node != null; node = node.getNextSibling()) {
                    if (!(node instanceof Element field)) {
                        continue;
                    }
                    String name = field.getAttribute("name");
                    if (field.getTagName().equals("field")) {
                        Method setter = setter(type, name);
                        Class<?> parameter = setter.getParameterTypes()[0];
                        int scalar = 17 + fixed.size();
                        Object value;
                        if (parameter.isEnum()) {
                            value = parameter.getEnumConstants()[0];
                            scalar = ((Number) parameter.getMethod("value").invoke(value)).intValue();
                        } else if (parameter == byte.class) {
                            value = Byte.valueOf((byte) scalar);
                        } else if (parameter == int.class) {
                            value = Integer.valueOf(scalar);
                        } else if (parameter == long.class) {
                            value = Long.valueOf(scalar);
                        } else {
                            throw new IllegalArgumentException("Unsupported field " + setter);
                        }
                        setter.invoke(encoder, value);
                        fixed.add(Integer.toString(scalar));
                    } else if (field.getTagName().equals("data")) {
                        byte[] value = {(byte) ('a' + variableIndex++), '!', '~'};
                        String putter = "put" + Character.toUpperCase(name.charAt(0)) + name.substring(1);
                        type.getMethod(putter, byte[].class, int.class, int.class)
                            .invoke(encoder, value, 0, value.length);
                    } else {
                        throw new IllegalArgumentException("Unsupported field " + field.getTagName());
                    }
                }
                int size = (int) type.getMethod("encodedLength").invoke(encoder) + 8;
                System.out.printf("%s\t%s\t%s\t%s%n", schema.getAttribute("id"),
                    template.getAttribute("id"), String.join(",", fixed),
                    HexFormat.of().formatHex(bytes, 0, size));
            }
        }
    }

    private static Method setter(Class<?> type, String name) {
        for (Method method : type.getMethods()) {
            if (method.getName().equals(name) && method.getParameterCount() == 1) {
                return method;
            }
        }
        throw new IllegalArgumentException("No setter for " + name + " in " + type.getName());
    }
}
